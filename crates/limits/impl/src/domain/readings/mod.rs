//! The readings' machine: the one owner of what is known of every agent's
//! limits. It decides when they are read, whether a claim counts, how it
//! changes the account, what is kept of it, and says at one instant how every
//! limit stands.
//!
//! Its parts, all decided in one step since a claim touches each of them:
//!
//! - [`schedule`] — when each agent's limits are read;
//! - [`kept`] — the readings kept, and what their journal still lacks;
//! - [`last`] — the accounts as they stood last, for the next start.
//!
//! The rules it holds itself:
//!
//! - A CLAIM OF CLAUDE'S COUNTS only behind an answer of its API
//!   ([`witnessed`]). It was read between that answer's start and the claim's
//!   arrival, and is as old as the start: panes answer side by side, and one
//!   that began before a refill can end after another told of it. Its own
//!   times are what the check does not trust. A replay is no such answer.
//! - A REPLAY NEVER BEATS LIVE DATA: once an agent's sessions told of its
//!   account in this run, what a session file still holds of it is dropped.
//! - NOTHING IS SAID OF ANY LIMIT before the journal and the last accounts
//!   were looked for. Then all is said at one instant, at every reading that
//!   changed something and every half minute, and whoever hears it says the
//!   same.

pub mod kept;
pub mod last;
pub mod schedule;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use keepdeck_fsm::{to, Next, Owed};

use super::account::{merged, Account, Known};
use super::activity::{witnessed, Counters};
use super::burn::burn;
use super::forecast::{forecast, STALE_MS};
use super::judgement::{Judged, Judgement};
use super::reading::LimitWindow;
use super::series::Read;
use super::slots::{moved, moved_among, Move, Slots, Told};
use super::standing::{AccountStanding, AgentStanding, ExtraStanding, Standing, WindowStanding};
use kept::{Ask, Journal, Kept, Line, Portion};
use last::{Accounts, Last, LastAsk};
use schedule::{Ended, Schedule};

/// How often what is said of the limits is said anew: a forecast ages, and a
/// reset passes, without any reading.
const BEAT: Duration = Duration::from_secs(30);

/// What proves that a claim is news.
#[derive(Clone, Debug, PartialEq)]
pub enum Witness {
    /// The agent sends its limits only when they are new.
    NotNeeded,
    /// It needs one, and this claim came without.
    Missing,
    Seen(Counters),
}

/// What a session said of its agent's account.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    pub agent: String,
    pub pane: Option<String>,
    /// None where the report held only the witness.
    pub known: Option<Known>,
    pub witness: Witness,
    /// Read from what the session's file already held.
    pub replay: bool,
    /// When the report says it was made.
    pub taken_at: Option<i64>,
}

/// Which part's time ran, by its attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Timer {
    Schedule(u64),
    Kept(u64),
    Last(u64),
    Beat(u64),
}

/// Instants are the clock's, in milliseconds since the epoch.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// The agent has a source of its limits, a first one or another.
    Declared { agent: String },
    Gone { agent: String },
    /// Its first process started; its last one ended.
    Started { agent: String },
    Stopped { agent: String },
    Hidden(bool),
    /// The page began anew: it tells of the sources, of who runs and whether
    /// it is hidden from the start, and the one before it answers no more.
    PageAnew,
    Claimed { claim: Claim, now: i64 },
    /// The pane has a new session, or its process ended, or it was closed:
    /// what its counters were says nothing of the next.
    Anew { pane: String },
    /// The read of the attempt named ended: with an account, or without.
    Read { attempt: u64, answer: Option<Known>, now: i64 },
    JournalLoaded { attempt: u64, journal: Option<Journal>, now: i64 },
    JournalWritten { attempt: u64, landed: bool },
    JournalCopied { attempt: u64, good: bool },
    LastLoaded { attempt: u64, accounts: Option<Accounts>, now: i64 },
    LastSaved { attempt: u64, landed: bool },
    /// The peaks have all portions up to this one in their file.
    Settled { portion: u64 },
    TimeOver(Timer),
    /// The time, as asked for.
    Looked { now: i64 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Read the agent's limits from its source.
    Read { attempt: u64, agent: String },
    Journal { attempt: u64, ask: Ask },
    Last { attempt: u64, ask: LastAsk },
    /// Hand these readings to the peaks.
    Hand { portion: Portion, now: i64 },
    /// Say how every limit stands, to the alarms.
    Say(Judgement),
    /// Tell the time.
    Look,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    accounts: Accounts,
    /// The agents whose sessions told of their account in this run.
    live: BTreeSet<String>,
    /// Each pane's counters at its last claim.
    counters: BTreeMap<String, Counters>,
    slots: Slots,
    /// Something came to be known that the kept readings may tell more of:
    /// the journal, or an agent's first account of this run. With no account
    /// before it, no report shows what moved.
    unmatched: bool,
    /// What moved, still to be handed to the peaks.
    moves: Vec<Move>,
    schedule: Schedule,
    kept: Kept,
    last: Last,
    beat: u64,
    standing: Option<Standing>,
}

pub fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    let mut effects = Vec::new();
    match event {
        Event::Declared { agent } => next.schedule.declared(&agent),
        Event::Gone { agent } => next.schedule.gone(&agent),
        Event::Started { agent } => next.schedule.started(&agent),
        Event::Stopped { agent } => next.schedule.stopped(&agent),
        Event::Hidden(hidden) => next.schedule.hidden(hidden),
        Event::PageAnew => next.schedule.anew(),
        Event::Claimed { claim, now } => {
            let agent = claim.agent.clone();
            if let Some(known) = next.counted(claim, now) {
                if next.accept(&agent, known, now) {
                    next.last.changed();
                    effects = next.told(&[agent], now);
                }
            }
        }
        Event::Anew { pane } => {
            next.counters.remove(&pane);
        }
        Event::Read { attempt, answer, now } => {
            let asked = next.schedule.out().find(|(out, _)| *out == attempt).map(|(_, agent)| agent.to_string());
            let how = if answer.is_some() { Ended::Answered } else { Ended::Failed };
            if let (true, Some(agent), Some(known)) = (next.schedule.ended(attempt, how), asked, answer) {
                // Its provider looked no later than the answer arrived.
                if next.accept(&agent, read_by(known, now), now) {
                    next.last.changed();
                    effects = next.told(&[agent], now);
                }
            }
        }
        Event::JournalLoaded { attempt, journal, now } => {
            let first = !next.kept.begun();
            let mut portion = next.kept.loaded(attempt, journal, now);
            let read = portion.is_some();
            next.unmatched |= read;
            if let Some(portion) = &mut portion {
                next.join_found(std::mem::take(&mut portion.moves));
                portion.moves = std::mem::take(&mut next.moves);
            }
            effects.extend(portion.map(|portion| Effect::Hand { portion, now }));
            if read || (first && next.kept.begun()) {
                effects.extend(next.told_all(now));
            }
        }
        Event::JournalWritten { attempt, landed } => next.kept.written(attempt, landed),
        Event::JournalCopied { attempt, good } => next.kept.copied(attempt, good),
        Event::LastLoaded { attempt, accounts, now } => {
            if next.last.loaded(attempt, accounts.is_some()) {
                // By the same rules as any report, so it does not matter
                // which lands first. What the file held is no change to it.
                for (agent, known) in accounts.unwrap_or_default() {
                    next.accept(&agent, known, now);
                }
                // An echo of what the journal has: kept only where it is seen
                // beside it.
                if next.kept.begun() {
                    effects = next.told_all(now);
                }
            }
        }
        Event::LastSaved { attempt, landed } => next.last.saved(attempt, landed),
        Event::Settled { portion } => next.kept.settled(portion),
        Event::TimeOver(Timer::Schedule(attempt)) => next.schedule.time_over(attempt),
        Event::TimeOver(Timer::Kept(attempt)) => next.kept.time_over(attempt),
        Event::TimeOver(Timer::Last(attempt)) => next.last.time_over(attempt),
        Event::TimeOver(Timer::Beat(beat)) => {
            if beat == next.beat {
                next.beat += 1;
                effects.push(Effect::Look);
            }
        }
        Event::Looked { now } => effects.extend(next.judge(now).map(Effect::Say)),
    }
    next.last.go_on(&next.accounts);
    effects.into_iter().fold(to(next), Next::run)
}

pub fn work(state: &State) -> Owed<Effect, Event> {
    let mut owed = Owed::nothing().after(BEAT, Event::TimeOver(Timer::Beat(state.beat)));
    for (attempt, agent) in state.schedule.out() {
        owed = owed.run(Effect::Read { attempt, agent: agent.into() });
    }
    for (attempt, ask) in state.kept.asks() {
        owed = owed.run(Effect::Journal { attempt, ask });
    }
    for (attempt, ask) in state.last.asks() {
        owed = owed.run(Effect::Last { attempt, ask });
    }
    let schedule = state.schedule.times().map(|(attempt, lasts)| (Timer::Schedule(attempt), lasts));
    let kept = state.kept.times().into_iter().map(|(attempt, lasts)| (Timer::Kept(attempt), lasts));
    let last = state.last.times().into_iter().map(|(attempt, lasts)| (Timer::Last(attempt), lasts));
    schedule.chain(kept).chain(last).fold(owed, |owed, (timer, lasts)| owed.after(lasts, Event::TimeOver(timer)))
}

impl State {
    /// How every limit stood when it was last judged, for whoever shows it.
    /// None before the journal and the last accounts were looked for: that
    /// is no word on whether there are any.
    pub fn standing(&self) -> Option<&Standing> {
        self.standing.as_ref()
    }

    /// What of a claim counts, dated as it is to be taken.
    fn counted(&mut self, claim: Claim, now: i64) -> Option<Known> {
        let Claim { agent, pane, known, witness, replay, taken_at } = claim;
        let mut answered_in = None;
        if witness != Witness::NotNeeded {
            if replay {
                return None;
            }
            let sent = match witness {
                Witness::Seen(counters) => Some(counters),
                Witness::NotNeeded | Witness::Missing => None,
            };
            // Its counters are compared with those of the same pane before.
            let pane = pane.as_ref()?;
            let (counters, took) = witnessed(self.counters.get(pane), sent);
            if let Some(counters) = counters {
                self.counters.insert(pane.clone(), counters);
            }
            answered_in = Some(took?);
        }
        let known = known?;
        if replay && self.live.contains(&agent) {
            return None;
        }
        if !replay {
            self.live.insert(agent);
        }
        // Read by its own time or, where that is not trusted, by its arrival;
        // earlier where the claim says it was made before.
        let by = if answered_in.is_some() { now } else { known.account.at() };
        let by = taken_at.map_or(by, |taken| taken.min(by));
        let mut known = match answered_in {
            Some(took) => read_from(known, by.saturating_sub(took)),
            None => known,
        };
        if let Account::Reported { pane: from, .. } = &mut known.account {
            *from = pane;
        }
        Some(read_by(known, by))
    }

    /// Merge what is known now into the agent's account. Whether it changed
    /// anything.
    fn accept(&mut self, agent: &str, known: Known, now: i64) -> bool {
        let held = self.accounts.get(agent);
        let first = held.is_none();
        let next = merged(held, known);
        if held == Some(&next) {
            return false;
        }
        // Between the accounts, not from the report: a window leaves an
        // account only when a whole report newer than it lacks it, so what
        // is missing here is gone for sure.
        let before = held.map(|held| told_of(agent, held, now)).unwrap_or_default();
        self.join(moved(&before, &told_of(agent, &next, now)));
        self.unmatched |= first;
        self.accounts.insert(agent.into(), next);
        self.part();
        true
    }

    fn join(&mut self, moves: Vec<Move>) {
        self.moves.extend(moves.iter().cloned());
        self.slots.join(moves);
    }

    /// Join what the kept readings show to have moved, but for what is known
    /// to be one limit already.
    fn join_found(&mut self, mut moves: Vec<Move>) {
        moves.retain(|moved| self.slots.limit_of(&moved.from) != self.slots.limit_of(&moved.to));
        self.join(moves);
        self.part();
    }

    /// Two windows of one account are two limits, and what was thought to
    /// have moved between them did not.
    fn part(&mut self) {
        for (agent, known) in &self.accounts {
            let windows: Vec<_> = known.account.filed(agent).into_iter().map(|(window, _)| window).collect();
            self.slots.part(&windows);
        }
        let slots = &self.slots;
        self.moves.retain(|moved| slots.limit_of(&moved.from) == slots.limit_of(&moved.to));
    }

    /// Keep what the accounts of `agents` say now, hand it to the peaks, and
    /// say how all stands.
    fn told(&mut self, agents: &[String], now: i64) -> Vec<Effect> {
        let mut lines = Vec::new();
        for agent in agents {
            let Some(known) = self.accounts.get(agent) else { continue };
            let Account::Reported { pane, .. } = &known.account else { continue };
            for (window, read) in known.account.filed(agent) {
                lines.push(Line { window, read: read.read(now), pane: pane.clone() });
            }
        }
        let mut portion = self.kept.take(lines, now);
        if std::mem::take(&mut self.unmatched) {
            self.join_found(moved_among(&self.kept.ends()));
        }
        if !self.moves.is_empty() {
            portion = portion.or_else(|| self.kept.hand_moves());
            if let Some(portion) = &mut portion {
                portion.moves = std::mem::take(&mut self.moves);
            }
        }
        let portion = portion.map(|portion| Effect::Hand { portion, now });
        portion.into_iter().chain(self.judge(now).map(Effect::Say)).collect()
    }

    fn told_all(&mut self, now: i64) -> Vec<Effect> {
        let agents: Vec<String> = self.accounts.keys().cloned().collect();
        self.told(&agents, now)
    }

    /// Judge how every known limit stands at `now`; not before both files
    /// were looked for.
    fn judge(&mut self, now: i64) -> Option<Judgement> {
        if !self.kept.begun() || !self.last.begun() {
            return None;
        }
        let old = |read_at: i64| now - read_at > STALE_MS;
        let mut judged = Vec::new();
        let mut agents = Vec::new();
        for (agent, known) in &self.accounts {
            let account = match &known.account {
                Account::Unavailable { .. } => AccountStanding::Unavailable,
                Account::Reported { extra, .. } => {
                    let mut windows = Vec::new();
                    for (window, held) in known.account.filed(agent) {
                        let limit = self.slots.limit_of(&window).clone();
                        let reads = self.series(&window);
                        let forecast = forecast(&reads, &held.period, now);
                        judged.push(Judged { limit: limit.clone(), read: held.read(now), forecast });
                        windows.push(WindowStanding {
                            limit,
                            period: held.period,
                            used_pct: held.used_pct,
                            read_at: held.read_at,
                            old: old(held.read_at),
                            parts: held.parts.clone(),
                            over: held.period.over(now),
                            forecast,
                            burn: burn(&reads, &held.period, &forecast, now),
                        });
                    }
                    let extra = extra.clone().map(|extra| ExtraStanding { old: old(extra.read_at), extra });
                    AccountStanding::Reported { windows, extra }
                }
            };
            let reported_at = known.account.at();
            agents.push(AgentStanding { agent: agent.clone(), reported_at, old: old(reported_at), account });
        }
        let number = self.standing.as_ref().map_or(1, |last| last.number + 1);
        self.standing = Some(Standing { number, at: now, agents });
        Some(Judgement { at: now, limits: judged })
    }

    /// The readings of the limit `window` is one of, under all its windows,
    /// in order of time.
    fn series(&self, window: &LimitWindow) -> Vec<Read> {
        let mut reads: Vec<Read> = self.slots.windows_of(window).iter().flat_map(|window| self.kept.reads(window)).collect();
        reads.sort_by_key(|read| read.at);
        reads
    }
}

fn told_of(agent: &str, known: &Known, now: i64) -> Vec<Told> {
    known.account.filed(agent).into_iter().map(|(window, held)| Told { window, read: held.read(now) }).collect()
}

/// The account as read by its provider no later than `by`.
fn read_by(mut known: Known, by: i64) -> Known {
    if let Account::Reported { windows, .. } = &mut known.account {
        windows.iter_mut().for_each(|window| window.read_by = Some(by));
    }
    known
}

/// The account as read by its provider, all of it, no earlier than `from`.
fn read_from(known: Known, from: i64) -> Known {
    let account = match known.account {
        Account::Unavailable { .. } => Account::Unavailable { at: from },
        Account::Reported { mut windows, mut extra, pane, .. } => {
            windows.iter_mut().for_each(|window| window.read_at = from);
            extra.iter_mut().for_each(|extra| extra.read_at = from);
            Account::Reported { windows, extra, at: from, pane }
        }
    };
    Known { account, stated_at: known.stated_at.map(|_| from) }
}
