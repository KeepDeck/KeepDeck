//! When each agent's limits are read from its provider.
//!
//! - Once when its source is declared; then every minute while the agent
//!   runs, and at once when it starts, unless an answer is under a minute
//!   old.
//! - A read that failed is tried again after 5, 15 and 30 seconds, then with
//!   the next minute: an agent that has just started often cannot answer yet.
//!   For an agent that does not run it is not tried again.
//! - Not while the page is hidden. What fell due meanwhile is read when it is
//!   shown, once.
//! - An answer to a run that ended, or of a source since replaced, is
//!   dropped: the agent may have started anew under another login.
//! - One that stays out past its deadline has failed.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use keepdeck_fsm::pause::{pause, LONGEST};

/// Between two reads, and how long an answer counts as fresh.
const PACE: Duration = LONGEST;

/// Longer than any read may take by its own bounds: 10 s for a plugin's
/// request, about 21 s for one that must start its helper first.
const DEADLINE: Duration = Duration::from_secs(45);

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// Nothing to do until the agent starts.
    Rest,
    /// To be read as soon as the page is shown.
    Due,
    /// Read, and not answered yet.
    Out(u64),
    /// Not to be read before the time is over: after an answer, or a failure.
    Pause { attempt: u64, lasts: Duration },
}

#[derive(Clone, Debug, PartialEq)]
struct Source {
    /// Failures in a row since the agent started or last answered.
    failed: u32,
    stage: Stage,
}

/// How a read ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Answered,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schedule {
    sources: BTreeMap<String, Source>,
    /// The agents that run, with a source or without: one may come later, or
    /// go and come back.
    running: BTreeSet<String>,
    hidden: bool,
    /// The next attempt; never used twice.
    next: u64,
}

impl Schedule {
    /// The agent has a source, whether its first or one in place of another:
    /// whatever was asked of the one before is no longer waited for.
    pub fn declared(&mut self, agent: &str) {
        self.sources.insert(agent.into(), Source { failed: 0, stage: Stage::Due });
        self.go_on();
    }

    pub fn gone(&mut self, agent: &str) {
        self.sources.remove(agent);
    }

    pub fn started(&mut self, agent: &str) {
        if !self.running.insert(agent.into()) {
            return;
        }
        let Some(source) = self.sources.get_mut(agent) else { return };
        source.failed = 0;
        if source.stage == Stage::Rest {
            source.stage = Stage::Due;
        }
        self.go_on();
    }

    pub fn stopped(&mut self, agent: &str) {
        if !self.running.remove(agent) {
            return;
        }
        let Some(source) = self.sources.get_mut(agent) else { return };
        source.stage = match source.stage {
            // An answer stays fresh; what waits for the page is still read,
            // for it may be the source's first.
            Stage::Pause { attempt, lasts } if source.failed == 0 => Stage::Pause { attempt, lasts },
            Stage::Due => Stage::Due,
            _ => Stage::Rest,
        };
    }

    /// Whoever told of the sources and the agents tells of them anew.
    pub fn anew(&mut self) {
        *self = Schedule { next: self.next, ..Schedule::default() };
    }

    pub fn hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
        self.go_on();
    }

    /// The read of the attempt named ended. Whether it still counts: the
    /// answer of one that does not is dropped.
    pub fn ended(&mut self, attempt: u64, how: Ended) -> bool {
        let next = self.next;
        let Some((agent, source)) = self.sources.iter_mut().find(|(_, source)| source.stage == Stage::Out(attempt)) else {
            return false;
        };
        source.failed = match how {
            Ended::Answered => 0,
            Ended::Failed => source.failed + 1,
        };
        source.stage = match how {
            Ended::Answered => Stage::Pause { attempt: next, lasts: PACE },
            Ended::Failed if self.running.contains(agent) => Stage::Pause { attempt: next, lasts: pause(source.failed) },
            Ended::Failed => Stage::Rest,
        };
        self.next += 1;
        true
    }

    /// The time of the attempt named is over: its pause, or its deadline.
    pub fn time_over(&mut self, attempt: u64) {
        if self.ended(attempt, Ended::Failed) {
            return;
        }
        let paused = |source: &Source| matches!(source.stage, Stage::Pause { attempt: of, .. } if of == attempt);
        let Some((agent, source)) = self.sources.iter_mut().find(|(_, source)| paused(source)) else { return };
        source.stage = if self.running.contains(agent) { Stage::Due } else { Stage::Rest };
        self.go_on();
    }

    /// The reads that are out: attempt and agent.
    pub fn out(&self) -> impl Iterator<Item = (u64, &str)> {
        self.sources.iter().filter_map(|(agent, source)| match source.stage {
            Stage::Out(attempt) => Some((attempt, agent.as_str())),
            _ => None,
        })
    }

    /// The times running, each with the attempt [`Schedule::time_over`] is to
    /// hear of.
    pub fn times(&self) -> impl Iterator<Item = (u64, Duration)> + '_ {
        self.sources.values().filter_map(|source| match source.stage {
            Stage::Out(attempt) => Some((attempt, DEADLINE)),
            Stage::Pause { attempt, lasts } => Some((attempt, lasts)),
            Stage::Rest | Stage::Due => None,
        })
    }

    /// Send what is due, if the page is shown.
    fn go_on(&mut self) {
        if self.hidden {
            return;
        }
        for source in self.sources.values_mut().filter(|source| source.stage == Stage::Due) {
            source.stage = Stage::Out(self.next);
            self.next += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODEX: &str = "codex";

    fn declared() -> Schedule {
        let mut schedule = Schedule::default();
        schedule.declared(CODEX);
        schedule
    }

    fn running() -> Schedule {
        let mut schedule = declared();
        schedule.started(CODEX);
        schedule
    }

    /// The one read that is out.
    fn out(schedule: &Schedule) -> Option<u64> {
        let out: Vec<_> = schedule.out().collect();
        assert!(out.len() <= 1, "{out:?}");
        out.first().map(|(attempt, _)| *attempt)
    }

    /// The one time that runs, in seconds.
    fn time(schedule: &Schedule) -> Option<u64> {
        schedule.times().next().map(|(_, lasts)| lasts.as_secs())
    }

    fn end(schedule: &mut Schedule, how: Ended) {
        let attempt = out(schedule).expect("a read is out");
        assert!(schedule.ended(attempt, how));
    }

    fn wait(schedule: &mut Schedule) {
        let (attempt, _) = schedule.times().next().expect("a time runs");
        schedule.time_over(attempt);
    }

    #[test]
    fn a_source_is_read_once_and_then_every_minute_while_its_agent_runs() {
        let mut idle = declared();
        end(&mut idle, Ended::Answered);
        wait(&mut idle);
        assert_eq!((out(&idle), time(&idle)), (None, None), "it does not run");
        let mut schedule = running();
        for _ in 0..3 {
            end(&mut schedule, Ended::Answered);
            assert_eq!((out(&schedule), time(&schedule)), (None, Some(60)));
            wait(&mut schedule);
            assert!(out(&schedule).is_some());
        }
    }

    #[test]
    fn a_start_reads_at_once_unless_an_answer_is_fresh() {
        let mut schedule = declared();
        end(&mut schedule, Ended::Answered);
        schedule.started(CODEX);
        assert_eq!(out(&schedule), None, "answered under a minute ago");
        wait(&mut schedule);
        assert!(out(&schedule).is_some());
        let mut schedule = declared();
        end(&mut schedule, Ended::Failed);
        assert_eq!(time(&schedule), None, "not tried again while it does not run");
        schedule.started(CODEX);
        assert!(out(&schedule).is_some());
    }

    #[test]
    fn a_failed_read_is_tried_again_soon_and_then_with_the_pace() {
        let mut schedule = running();
        for seconds in [5, 15, 30, 60, 60] {
            end(&mut schedule, Ended::Failed);
            assert_eq!(time(&schedule), Some(seconds));
            wait(&mut schedule);
        }
        end(&mut schedule, Ended::Answered);
        wait(&mut schedule);
        end(&mut schedule, Ended::Failed);
        assert_eq!(time(&schedule), Some(5), "an answer starts the count anew");
        schedule.stopped(CODEX);
        schedule.started(CODEX);
        assert!(out(&schedule).is_some(), "the pause was the ended run's");
        end(&mut schedule, Ended::Failed);
        assert_eq!(time(&schedule), Some(5), "and so was the count");
        schedule.declared(CODEX);
        end(&mut schedule, Ended::Failed);
        assert_eq!(time(&schedule), Some(5), "another source counts its own");
    }

    #[test]
    fn an_answer_stays_fresh_though_the_agent_starts_anew() {
        let mut schedule = running();
        end(&mut schedule, Ended::Answered);
        schedule.stopped(CODEX);
        schedule.started(CODEX);
        assert_eq!((out(&schedule), time(&schedule)), (None, Some(60)));
    }

    #[test]
    fn an_agent_that_runs_is_read_every_minute_whenever_its_source_comes() {
        let read_again = |schedule: &mut Schedule| {
            end(schedule, Ended::Answered);
            wait(schedule);
            out(schedule).is_some()
        };
        let mut late = Schedule::default();
        late.started(CODEX);
        late.declared(CODEX);
        assert!(read_again(&mut late));
        let mut back = running();
        back.gone(CODEX);
        back.declared(CODEX);
        assert!(read_again(&mut back));
        let mut ended = running();
        ended.gone(CODEX);
        ended.stopped(CODEX);
        ended.declared(CODEX);
        assert!(!read_again(&mut ended), "it stopped while it had none");
    }

    #[test]
    fn a_source_declared_while_hidden_is_read_though_its_agent_came_and_went() {
        let mut schedule = Schedule::default();
        schedule.hidden(true);
        schedule.declared(CODEX);
        schedule.started(CODEX);
        schedule.stopped(CODEX);
        schedule.hidden(false);
        assert!(out(&schedule).is_some());
    }

    #[test]
    fn hidden_for_long_and_shown_it_reads_each_source_once() {
        let mut schedule = running();
        end(&mut schedule, Ended::Answered);
        schedule.hidden(true);
        wait(&mut schedule);
        assert_eq!((out(&schedule), time(&schedule)), (None, None));
        schedule.hidden(false);
        let first = out(&schedule);
        assert!(first.is_some());
        schedule.hidden(false);
        assert_eq!(out(&schedule), first);
    }

    #[test]
    fn the_answer_of_a_run_that_ended_or_a_source_replaced_is_dropped() {
        for change in [
            (|schedule| schedule.declared(CODEX)) as fn(&mut Schedule),
            |schedule| {
                schedule.stopped(CODEX);
                schedule.started(CODEX);
            },
            |schedule| schedule.gone(CODEX),
        ] {
            let mut schedule = running();
            let old = out(&schedule).unwrap();
            change(&mut schedule);
            let now = schedule.clone();
            assert!(!schedule.ended(old, Ended::Answered));
            schedule.time_over(old);
            assert_eq!(schedule, now);
            assert_ne!(out(&schedule), Some(old));
        }
    }

    #[test]
    fn a_read_without_an_answer_has_failed() {
        let mut schedule = running();
        let silent = out(&schedule).unwrap();
        assert_eq!(time(&schedule), Some(45));
        wait(&mut schedule);
        assert_eq!((out(&schedule), time(&schedule)), (None, Some(5)));
        assert!(!schedule.ended(silent, Ended::Answered), "too late");
    }

    #[test]
    fn one_agent_changes_nothing_for_another() {
        let mut schedule = running();
        let codex = out(&schedule).unwrap();
        schedule.declared("kimi");
        schedule.started("kimi");
        schedule.gone("kimi");
        assert_eq!(out(&schedule), Some(codex));
    }
}
