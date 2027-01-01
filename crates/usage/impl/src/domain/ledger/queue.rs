//! Only a session's first batch can be decided. Among those ready to
//! proceed the oldest goes first. Timers keep their original queue order.

use super::{Arc, Batch, Map, Session, Set, Turn};
use crate::domain::model::UsageCall;
use rpds::VectorSync;

#[derive(Clone, Debug)]
pub(super) struct Waiting {
    pub(super) number: u64,
    pub(super) batch: Arc<Batch>,
    pub(super) turn: Turn,
    /// The number of the end it was read from.
    end: Option<u64>,
    /// Joining one report must not copy all earlier calls in the burst.
    more: VectorSync<Vec<UsageCall>>,
    earliest: f64,
}

fn earliest(calls: &[UsageCall]) -> f64 {
    calls.iter().fold(f64::INFINITY, |at, call| at.min(call.at))
}

#[derive(Clone, Debug, Default)]
pub(super) struct Queue {
    pub(super) batches: Map<u64, Waiting>,
    sessions: Map<Session, Set<u64>>,
    ready: Set<u64>,
    /// Blocked by an unreadable bucket until a reload or a successful set-aside.
    stuck: Set<u64>,
    /// Once delayed, a batch stays delayed until it leaves the queue.
    timely: Set<u64>,
    gathering: Map<(Session, String), u64>,
    tickets: Map<u64, u64>,
    pub(super) timers: Map<u64, Turn>,
}

impl Queue {
    pub(super) fn delayed(&self) -> usize {
        self.batches.size() - self.timely.size()
    }

    pub(super) fn delay_all(&mut self) {
        self.timely = Set::default();
    }

    pub(super) fn read_from(&self, session: &Session, booked_to: f64) -> f64 {
        let numbers = self.sessions.get(session).into_iter().flatten();
        numbers.fold(booked_to, |at, number| {
            at.min(self.batches[number].earliest)
        })
    }

    pub(super) fn next(&self) -> Option<&Waiting> {
        self.batches.get(self.ready.first()?)
    }

    fn failed(&self, number: u64) -> bool {
        self.stuck.contains(&number)
            || matches!(
                self.batches[&number].turn,
                Turn::Rest(_) | Turn::OnceMore | Turn::LastLook | Turn::Aside
            )
    }

    fn first(&self, session: &Session) -> Option<u64> {
        self.sessions.get(session)?.first().copied()
    }

    /// Reconsider the head when the session is found or lost.
    pub(super) fn refresh(&mut self, session: &Session, known: bool) {
        if let Some(number) = self.first(session) {
            self.refresh_head(number, known);
        }
    }

    fn refresh_head(&mut self, number: u64, known: bool) {
        let due = match self.batches[&number].turn {
            Turn::Try(_) | Turn::OnceMore | Turn::LastLook => !self.stuck.contains(&number),
            Turn::Aside => true,
            Turn::Gathering(_) | Turn::Rest(_) => false,
        };
        if known && due {
            self.ready.insert_mut(number);
        } else {
            self.ready.remove_mut(&number);
        }
    }

    pub(super) fn unstuck(&mut self) {
        // Only a known head can be blocked while deciding its facts.
        for number in std::mem::take(&mut self.stuck).iter() {
            self.refresh_head(*number, true);
        }
    }

    fn delay_session(&mut self, session: &Session) {
        for number in &self.sessions[session] {
            self.timely.remove_mut(number);
        }
    }

    pub(super) fn block(&mut self, number: u64) {
        self.stuck.insert_mut(number);
        self.ready.remove_mut(&number);
        self.delay_session(&Session::of(&self.batches[&number].batch));
    }

    pub(super) fn gathering(&self, session: &Session, batch: &Batch) -> Option<u64> {
        self.gathering
            .get(&(session.clone(), batch.place.pane_id.clone()))
            .copied()
    }

    pub(super) fn join(&mut self, number: u64, calls: Vec<UsageCall>) {
        let waiting = self.batches.get_mut(&number).expect("a gathering batch");
        waiting.earliest = waiting.earliest.min(earliest(&calls));
        waiting.more.push_back_mut(calls);
    }

    pub(super) fn push(
        &mut self,
        number: u64,
        batch: Batch,
        turn: Turn,
        end: Option<u64>,
        known: bool,
    ) {
        let session = Session::of(&batch);
        let head = self.first(&session);
        if !head.is_some_and(|head| self.failed(head)) {
            self.timely.insert_mut(number);
        }
        if let Turn::Gathering(ticket) = turn {
            self.gathering
                .insert_mut((session.clone(), batch.place.pane_id.clone()), number);
            self.tickets.insert_mut(ticket, number);
            self.timers.insert_mut(number, turn);
        }
        let earliest = earliest(&batch.calls);
        self.batches.insert_mut(
            number,
            Waiting {
                number,
                batch: Arc::new(batch),
                turn,
                end,
                more: VectorSync::default(),
                earliest,
            },
        );
        if let Some(numbers) = self.sessions.get_mut(&session) {
            numbers.insert_mut(number);
        } else {
            self.sessions.insert_mut(session, [number].into_iter().collect());
            self.refresh_head(number, known);
        }
    }

    /// A later gathering can end before the one at the head. It then waits
    /// its turn with the original pane, capture time and order of calls.
    pub(super) fn wake(&mut self, turn: Turn, unkept: &Map<Session, f64>) {
        let ticket = match turn {
            Turn::Gathering(ticket) | Turn::Rest(ticket) => ticket,
            _ => return,
        };
        let Some(&number) = self.tickets.get(&ticket) else {
            return;
        };
        if self.timers.get(&number) != Some(&turn) {
            return;
        }
        self.timers.remove_mut(&number);
        self.tickets.remove_mut(&ticket);
        let waiting = self.batches.get_mut(&number).expect("a batch with a timer");
        let session = Session::of(&waiting.batch);
        if matches!(turn, Turn::Gathering(_)) {
            self.gathering
                .remove_mut(&(session.clone(), waiting.batch.place.pane_id.clone()));
            if !waiting.more.is_empty() {
                let batch = Arc::make_mut(&mut waiting.batch);
                batch.calls.extend(waiting.more.iter().flatten().cloned());
                waiting.more = VectorSync::default();
            }
            waiting.turn = Turn::Try(0);
        } else {
            waiting.turn = Turn::OnceMore;
        }
        if self.first(&session) == Some(number) {
            self.refresh_head(number, !unkept.contains_key(&session));
        }
    }

    /// Only a head whose session is already in the store can be in flight.
    pub(super) fn retry(&mut self, number: u64, turn: Turn) {
        let was_failed = self.failed(number);
        let waiting = self.batches.get_mut(&number).expect("a batch in flight");
        let session = Session::of(&waiting.batch);
        waiting.turn = turn;
        if let Turn::Rest(ticket) = turn {
            self.tickets.insert_mut(ticket, number);
            self.timers.insert_mut(number, turn);
        }
        if !was_failed && self.failed(number) {
            self.delay_session(&session);
        }
        self.refresh_head(number, true);
    }

    pub(super) fn remove(&mut self, number: u64) -> Option<(Session, u64)> {
        let waiting = &self.batches[&number];
        let session = Session::of(&waiting.batch);
        let end = waiting.end;
        self.batches.remove_mut(&number);
        self.ready.remove_mut(&number);
        self.timely.remove_mut(&number);
        let numbers = self.sessions.get_mut(&session).expect("a head in flight");
        numbers.remove_mut(&number);
        if let Some(&next) = numbers.first() {
            self.refresh_head(next, true);
        } else {
            self.sessions.remove_mut(&session);
        }
        end.map(|number| (session, number))
    }
}
