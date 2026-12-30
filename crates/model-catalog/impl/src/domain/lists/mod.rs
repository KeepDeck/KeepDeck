//! The lists' machine: the one owner of the last list of every place, and of
//! when it is read again.
//!
//! - A list is read only because someone asked for it: there is no pace, and
//!   a read that failed is not tried again on its own.
//! - Whoever can do with the list that is held gets it at once. One that is
//!   due is read again meanwhile, and the answer says so.
//! - A choice is held against the list its ask is answered with. A list that
//!   lacks it may only be old, so whoever wants it settled waits for one read.
//! - One read at a time for a place: whoever asks while it is out waits for
//!   it, or goes on with the list held.
//! - A few places are read at once. The others wait their turn, and whoever
//!   asked for them waits with them.
//! - A failed read takes no list away. The next ask reads again.
//! - An answer of a read given up on, or of a plugin since replaced, is
//!   dropped.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use keepdeck_fsm::{stay, to, Next, Owed};

use keepdeck_lifecycle_api::ModelChoice;

use super::catalog::{Catalog, Gap};

/// How long a list counts as good, in milliseconds.
const GOOD_FOR: i64 = 5 * 60_000;

/// Longer than any read may take by its own bounds: 10 s for a plugin's
/// request, about 21 s for one that must start its helper first, 40 s for a
/// run of the CLI that is read.
const DEADLINE: Duration = Duration::from_secs(45);

/// The places held at once.
const PLACES: usize = 32;

/// The reads that run at once: each may be a process of its CLI, and all the
/// work owed is compared on every event.
const READS: usize = 8;

/// One lifetime of a workspace: its id may name another later.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorkspaceRef {
    pub id: String,
    pub instance: String,
}

/// Where a list is asked for: a CLI may offer others in another folder.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub agent: String,
    pub workspace: WorkspaceRef,
    pub cwd: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AskId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// The list that is held, if there is one.
    Held,
    /// One read from now on, or being read now.
    Fresh,
    /// The list that is held, if it has the choice; else as `Fresh`.
    Settled,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// No plugin offers a list for this agent.
    NotOffered,
    /// `gap` is what this list lacks of the choice asked with.
    Ready { catalog: Arc<Catalog>, age: Age, gap: Option<Gap> },
    /// No list is held, and the read failed.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Age {
    Fresh,
    /// It is due, and is being read again.
    Refreshing,
    /// The last read failed: this is the list before it.
    Stale,
}

#[derive(Clone, Debug, PartialEq)]
struct List {
    catalog: Arc<Catalog>,
    /// The CLI's version it was read with, where that is known.
    version: Option<String>,
    read_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
struct Waiting {
    ask: AskId,
    choice: Option<ModelChoice>,
}

/// A read that is out or waits its turn, and who waits for it.
#[derive(Clone, Debug, PartialEq)]
struct Out {
    attempt: u64,
    waiting: Vec<Waiting>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Held {
    list: Option<List>,
    /// The last read failed.
    failed: bool,
    out: Option<Out>,
    /// Higher for a place asked for later.
    asked: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The agents that offer a list.
    offered: BTreeSet<String>,
    places: BTreeMap<Place, Held>,
    /// The next attempt; never used twice.
    attempt: u64,
    asks: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The agent offers a list: for the first time, or by another plugin
    /// build than the one before.
    Declared { agent: String },
    Gone { agent: String },
    /// Whoever told of the agents tells of them anew.
    PageAnew,
    /// `choice` is what the list is to have, where that is asked; `version`
    /// is the CLI's, where it is known without asking the CLI.
    Asked { ask: AskId, place: Place, want: Want, choice: Option<ModelChoice>, version: Option<String>, now: i64 },
    /// The read of the attempt named ended: with a list and the CLI's version
    /// it was read with, or without.
    Read { attempt: u64, answer: Option<(Catalog, Option<String>)>, now: i64 },
    TimeOver(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Read { attempt: u64, place: Place },
    Answer { ask: AskId, answer: Answer },
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    let answers = match event {
        Event::Declared { agent } => next.declared(agent),
        Event::Gone { agent } => next.gone(&agent),
        Event::PageAnew => next.anew(),
        Event::Asked { ask, place, want, choice, version, now } => {
            next.asked(Waiting { ask, choice }, place, want, version.as_deref(), now)
        }
        Event::Read { attempt, answer, now } => {
            let list = answer.map(|(catalog, version)| List { catalog: Arc::new(catalog), version, read_at: now });
            next.ended(attempt, list)
        }
        Event::TimeOver(attempt) => next.ended(attempt, None),
    };
    let next = if next == *state { stay() } else { to(next) };
    answers.into_iter().fold(next, |next, (ask, answer)| next.run(Effect::Answer { ask, answer }))
}

/// The reads that run, each with its deadline: those wanted first. A later
/// one has a higher attempt, so it never takes the turn of one that runs.
pub fn work(state: &State) -> Owed<Effect, Event> {
    let mut reads: Vec<_> = state.places.iter().filter_map(|(place, held)| Some((held.out.as_ref()?.attempt, place))).collect();
    if reads.len() > READS {
        reads.select_nth_unstable_by_key(READS, |(attempt, _)| *attempt);
        reads.truncate(READS);
    }
    reads.sort_unstable_by_key(|(attempt, _)| *attempt);
    reads.into_iter().fold(Owed::nothing(), |owed, (attempt, place)| {
        owed.run(Effect::Read { attempt, place: place.clone() }).after(DEADLINE, Event::TimeOver(attempt))
    })
}

type Answers = Vec<(AskId, Answer)>;

impl State {
    fn declared(&mut self, agent: String) -> Answers {
        // Whoever waits hears from the plugin that is there now.
        self.places.retain(|place, held| {
            place.agent != agent || held.out.as_ref().is_some_and(|out| !out.waiting.is_empty())
        });
        for (_, held) in self.places.iter_mut().filter(|(place, _)| place.agent == agent) {
            held.list = None;
            held.failed = false;
            if let Some(out) = &mut held.out {
                out.attempt = self.attempt;
                self.attempt += 1;
            }
        }
        self.offered.insert(agent);
        Vec::new()
    }

    fn gone(&mut self, agent: &str) -> Answers {
        self.offered.remove(agent);
        let mut waited = Vec::new();
        self.places.retain(|place, held| {
            if place.agent != agent {
                return true;
            }
            waited.extend(held.out.take().into_iter().flat_map(|out| out.waiting));
            false
        });
        all(waited, &Answer::NotOffered)
    }

    fn anew(&mut self) -> Answers {
        let before = std::mem::take(self);
        self.attempt = before.attempt;
        let waited = before.places.into_values().filter_map(|held| held.out).flat_map(|out| out.waiting);
        all(waited, &Answer::Failed)
    }

    fn asked(&mut self, asked: Waiting, place: Place, want: Want, version: Option<&str>, now: i64) -> Answers {
        if !self.offered.contains(&place.agent) {
            return vec![(asked.ask, Answer::NotOffered)];
        }
        self.asks += 1;
        let held = self.places.entry(place).or_default();
        held.asked = self.asks;
        let due = held.due(version, now);
        let enough = |list: &&List| match want {
            Want::Held => true,
            Want::Fresh => false,
            Want::Settled => list.gap(&asked).is_none(),
        };
        let age = if due { Age::Refreshing } else { Age::Fresh };
        let at_once = held.list.as_ref().filter(enough).map(|list| (asked.ask, list.answer(&asked, age)));
        if at_once.is_none() || due {
            let out = held.out.get_or_insert_with(|| {
                self.attempt += 1;
                Out { attempt: self.attempt - 1, waiting: Vec::new() }
            });
            if at_once.is_none() {
                out.waiting.push(asked);
            }
        }
        self.push_out();
        at_once.into_iter().collect()
    }

    fn ended(&mut self, attempt: u64, list: Option<List>) -> Answers {
        let is_out = |held: &Held| held.out.as_ref().is_some_and(|out| out.attempt == attempt);
        let Some((place, held)) = self.places.iter_mut().find(|(_, held)| is_out(held)) else {
            return Vec::new();
        };
        let waited = held.out.take().map_or_else(Vec::new, |out| out.waiting);
        held.failed = list.is_none();
        held.list = list.or(held.list.take());
        let age = if held.failed { Age::Stale } else { Age::Fresh };
        let answers = match &held.list {
            Some(list) => waited.iter().map(|asked| (asked.ask, list.answer(asked, age))).collect(),
            None => {
                let place = place.clone();
                self.places.remove(&place);
                all(waited, &Answer::Failed)
            }
        };
        self.push_out();
        answers
    }

    /// No more places than may be held: those asked for longest ago go
    /// first. One that is being read stays, so there may be more for a while.
    fn push_out(&mut self) {
        while self.places.len() > PLACES {
            let idle = self.places.iter().filter(|(_, held)| held.out.is_none());
            let Some(oldest) = idle.min_by_key(|(_, held)| held.asked).map(|(place, _)| place.clone()) else { return };
            self.places.remove(&oldest);
        }
    }
}

impl List {
    fn gap(&self, asked: &Waiting) -> Option<Gap> {
        self.catalog.gap(asked.choice.as_ref()?)
    }

    fn answer(&self, asked: &Waiting, age: Age) -> Answer {
        Answer::Ready { catalog: Arc::clone(&self.catalog), age, gap: self.gap(asked) }
    }
}

impl Held {
    /// Whether the list is to be read again. A clock set back says nothing of
    /// a list's age, so that counts as old.
    fn due(&self, version: Option<&str>, now: i64) -> bool {
        let Some(list) = &self.list else { return true };
        let old = !(0..=GOOD_FOR).contains(&(now - list.read_at));
        let other = matches!((version, &list.version), (Some(now), Some(then)) if now != then);
        old || self.failed || other
    }
}

fn all(waited: impl IntoIterator<Item = Waiting>, answer: &Answer) -> Answers {
    waited.into_iter().map(|Waiting { ask, .. }| (ask, answer.clone())).collect()
}
