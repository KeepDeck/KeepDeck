//! Ownership of one compatible service. A request has a unique ticket even
//! if two opens race to cross the same launch boundary. A ticket is never
//! reused. A release only retires its own ticket.
use keepdeck_fsm::{stay, to, Next, Owed};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Ticket = u64;
type Generation = u64;

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Phase {
    #[default]
    Idle,
    Starting,
    Ready,
    // Wait for the process tree to be reaped before starting another.
    Stopping(Ticket),
}

#[derive(Clone, Default, Debug)]
pub(crate) struct State {
    generation: Generation,
    phase: Phase,
    pub(crate) waiting: BTreeSet<Ticket>,
    active: BTreeSet<Ticket>,
    failed: BTreeMap<Ticket, String>,
}

impl State {
    pub fn idle(&self) -> bool {
        self.phase == Phase::Idle && self.waiting.is_empty() && self.active.is_empty()
    }

    /// A server runs, or is about to.
    pub fn runs(&self) -> bool {
        self.phase != Phase::Idle
    }

    pub fn outcome(&self, ticket: Ticket) -> Option<Result<Generation, String>> {
        if self.active.contains(&ticket) {
            Some(Ok(self.generation))
        } else {
            self.failed.get(&ticket).cloned().map(Err)
        }
    }

    pub fn retired(&self, ticket: Ticket) -> bool {
        !self.active.contains(&ticket)
            && !self.waiting.contains(&ticket)
            && !self.failed.contains_key(&ticket)
            && self.phase != Phase::Stopping(ticket)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Event {
    Request(Ticket),
    Release(Ticket),
    Ready(Generation),
    Ended(Generation, String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Effect {
    Start(Generation),
    Stop(Generation),
}

pub(crate) fn update(state: &State, event: Event) -> Next<State, Effect> {
    let mut next = state.clone();
    match event {
        Event::Request(id) => {
            if !state.retired(id) {
                return stay();
            }
            if state.phase == Phase::Ready {
                next.active.insert(id);
            } else {
                next.waiting.insert(id);
            }
        }
        Event::Release(id) => {
            if next.failed.remove(&id).is_some() {
                return to(next);
            }
            if !next.waiting.remove(&id) && !next.active.remove(&id) {
                return stay();
            }
            if next.waiting.is_empty()
                && next.active.is_empty()
                && matches!(state.phase, Phase::Ready | Phase::Starting)
            {
                next.phase = Phase::Stopping(id);
            }
        }
        Event::Ready(generation) => {
            if generation != state.generation || state.phase != Phase::Starting {
                return stay();
            }
            next.phase = Phase::Ready;
            next.active.append(&mut next.waiting);
        }
        Event::Ended(generation, reason) => {
            if generation != state.generation || state.phase == Phase::Idle {
                return stay();
            }
            // Requests made during teardown belong to the next generation.
            if !matches!(state.phase, Phase::Stopping(_)) {
                for id in std::mem::take(&mut next.active)
                    .into_iter()
                    .chain(std::mem::take(&mut next.waiting))
                {
                    next.failed.insert(id, reason.clone());
                }
            }
            next.phase = Phase::Idle;
        }
    }
    if next.phase == Phase::Idle && !next.waiting.is_empty() {
        next.generation += 1;
        next.phase = Phase::Starting;
    }
    to(next)
}

pub(crate) fn work(state: &State) -> Owed<Effect, Event> {
    let owed = Owed::nothing();
    match state.phase {
        Phase::Idle => owed,
        Phase::Starting | Phase::Ready => owed.run(Effect::Start(state.generation)),
        Phase::Stopping(_) => owed.run(Effect::Stop(state.generation)),
    }
}

#[cfg(test)]
mod tests {
    use super::{Event::*, *};

    fn step(state: &mut State, event: Event) {
        if let Some(new) = update(state, event).state {
            *state = new;
        }
    }

    #[test]
    fn one_start_survives_first_cancellation_and_duplicate_release() {
        let mut s = State::default();
        step(&mut s, Request(1));
        let start = work(&s);
        step(&mut s, Request(2));
        step(&mut s, Release(1));
        assert_eq!(work(&s), start);
        step(&mut s, Ready(1));
        step(&mut s, Request(3));
        step(&mut s, Release(2));
        step(&mut s, Release(2));
        assert_eq!(s.outcome(3), Some(Ok(1)));
        step(&mut s, Release(3));
        assert_eq!(work(&s), Owed::nothing().run(Effect::Stop(1)));
        assert!(!s.retired(3) && s.runs());
        step(&mut s, Ended(1, String::new()));
        assert!(s.retired(3) && !s.runs());
    }

    #[test]
    fn late_ready_and_late_exit_cannot_take_over_the_next_start() {
        let mut s = State::default();
        for event in [Request(1), Release(1), Request(2), Ready(1)] {
            step(&mut s, event);
        }
        assert_eq!(s.outcome(2), None);
        assert_eq!(s.phase, Phase::Stopping(1));
        step(&mut s, Ended(1, String::new()));
        assert_eq!(work(&s), Owed::nothing().run(Effect::Start(2)));
        for event in [Ready(1), Ready(2), Ended(1, "late".into()), Release(1)] {
            step(&mut s, event);
        }
        assert_eq!(s.outcome(2), Some(Ok(2)));
    }

    #[test]
    fn one_failure_answers_every_waiter_and_only_a_new_request_retries() {
        for ready in [true, false] {
            let mut s = State::default();
            step(&mut s, Request(1));
            step(&mut s, Request(2));
            if ready {
                step(&mut s, Ready(1));
            }
            step(&mut s, Ended(1, "lost".into()));
            assert_eq!(s.phase, Phase::Idle);
            step(&mut s, Request(3));
            step(&mut s, Ready(2));
            for id in [1, 2] {
                assert_eq!(s.outcome(id), Some(Err("lost".into())));
                step(&mut s, Release(id));
            }
            assert_eq!(s.outcome(3), Some(Ok(2)));
        }
    }
}
