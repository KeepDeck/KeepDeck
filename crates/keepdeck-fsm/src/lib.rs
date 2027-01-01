#![doc = include_str!("../README.md")]

pub mod pause;

use std::time::Duration;

/// What `update` decided for one event: maybe a new state, and effects to do
/// once, because of this event, in the order listed.
///
/// Built with [`to`] or [`stay`], then [`Next::run`] for each effect. An event
/// may change nothing and still do something: `stay().run(effect)`.
#[derive(Debug, PartialEq)]
pub struct Next<S, F> {
    /// The new state, or `None` when the event changes no state.
    pub state: Option<S>,
    /// Effects done once, in this order, before the new state's work starts.
    pub effects: Vec<F>,
}

/// The machine moves to `state`.
pub fn to<S, F>(state: S) -> Next<S, F> {
    Next { state: Some(state), effects: Vec::new() }
}

/// The machine keeps its state.
pub fn stay<S, F>() -> Next<S, F> {
    Next { state: None, effects: Vec::new() }
}

impl<S, F> Next<S, F> {
    /// Do `effect` once, because of this event, after the ones already listed.
    pub fn run(mut self, effect: F) -> Self {
        self.effects.push(effect);
        self
    }
}

/// One piece of work a state needs while the machine is in it.
///
/// Its value is its identity: while a state keeps needing an equal value, the
/// work is not started again. So the value names its owner and its attempt,
/// and holds exactly what makes one piece of work different from another.
#[derive(Clone, Debug, PartialEq)]
pub enum Work<F, E> {
    /// An effect for the feature's handler. Started once; never stopped, even
    /// when the state stops needing it, so its result still comes back.
    Run(F),
    /// A timer: `E` arrives after the delay, unless the machine leaves every
    /// state that needs this timer first.
    After(Duration, E),
}

impl<F, E> Work<F, E> {
    /// The full key of a timer, including its delay. Effects and events
    /// without a key are matched by value alone.
    pub fn timer_key<K>(&self, event_key: impl Fn(&E) -> Option<K>) -> Option<(K, Duration)> {
        match self {
            Work::After(delay, event) => event_key(event).map(|key| (key, *delay)),
            Work::Run(_) => None,
        }
    }
}

/// Everything a state needs while the machine is in it, in the order new work
/// starts.
#[derive(Debug, PartialEq)]
pub struct Owed<F, E>(Vec<Work<F, E>>);

impl<F: PartialEq, E: PartialEq> Owed<F, E> {
    /// A state that needs nothing.
    pub fn nothing() -> Self {
        Owed(Vec::new())
    }

    /// The state needs `effect` done.
    pub fn run(self, effect: F) -> Self {
        self.with(Work::Run(effect))
    }

    /// The state needs `event` after `delay`, for as long as the machine stays.
    pub fn after(self, delay: Duration, event: E) -> Self {
        self.with(Work::After(delay, event))
    }

    /// Add work in bulk, keeping the first occurrence of each value. Event
    /// keys must agree with event equality and distinguish all keyed events.
    pub fn with_work_by_timer_key<K: Ord>(
        mut self,
        work: impl IntoIterator<Item = Work<F, E>>,
        event_key: impl Fn(&E) -> Option<K>,
    ) -> Self {
        self.0.extend(work);
        let mut previous = None;
        let mut unkeyed = Vec::<usize>::new();
        let mut duplicates = Vec::new();
        for (index, work) in self.0.iter().enumerate() {
            if let Some(key) = work.timer_key(&event_key) {
                if let Some((before, previous_key)) = &previous {
                    if key < *previous_key || (key == *previous_key && self.0[*before] != *work) {
                        self.dedup_unordered(event_key);
                        return self;
                    }
                    if key == *previous_key {
                        duplicates.push(index);
                        continue;
                    }
                }
                previous = Some((index, key));
            } else if unkeyed.iter().any(|&before| self.0[before] == *work) {
                duplicates.push(index);
            } else {
                unkeyed.push(index);
            }
        }
        self.remove_at(duplicates);
        self
    }

    fn dedup_unordered<K: Ord>(&mut self, event_key: impl Fn(&E) -> Option<K>) {
        const LINEAR_LIMIT: usize = 16;
        let mut duplicates = Vec::new();
        if self.0.len() <= LINEAR_LIMIT {
            duplicates.extend((0..self.0.len()).filter(|&index| self.0[..index].contains(&self.0[index])));
        } else {
            let mut indexed: Vec<_> = self.0.iter().enumerate().map(|(index, work)| (work.timer_key(&event_key), index)).collect();
            indexed.sort_unstable();
            for group in indexed.chunk_by(|(left, _), (right, _)| left == right) {
                for (offset, &(_, index)) in group.iter().enumerate().skip(1) {
                    if group[..offset].iter().any(|&(_, before)| self.0[before] == self.0[index]) {
                        duplicates.push(index);
                    }
                }
            }
            duplicates.sort_unstable();
        }
        self.remove_at(duplicates);
    }

    fn remove_at(&mut self, duplicates: Vec<usize>) {
        if duplicates.is_empty() {
            return;
        }
        let mut duplicates = duplicates.into_iter().peekable();
        let mut index = 0;
        self.0.retain(|_| {
            let remove = duplicates.next_if_eq(&index).is_some();
            index += 1;
            !remove
        });
    }

    /// The same work listed twice is needed once: it is one piece of work.
    fn with(mut self, work: Work<F, E>) -> Self {
        if !self.0.contains(&work) {
            self.0.push(work);
        }
        self
    }
}

/// The work in the order it was listed: the order the runtime starts it in.
impl<F, E> IntoIterator for Owed<F, E> {
    type Item = Work<F, E>;
    type IntoIter = std::vec::IntoIter<Work<F, E>>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn effects_keep_the_order_update_listed_them_in_with_or_without_a_new_state() {
        let moved: Next<u8, char> = to(1).run('a').run('b');
        assert_eq!(moved, Next { state: Some(1), effects: vec!['a', 'b'] });
        let stayed: Next<u8, char> = stay().run('b').run('a');
        assert_eq!(stayed, Next { state: None, effects: vec!['b', 'a'] });
    }

    #[test]
    fn work_keeps_the_order_it_was_listed_in() {
        let owed: Owed<char, u8> = Owed::nothing().after(SECOND, 1).run('b').run('a');
        let listed: Vec<_> = owed.into_iter().collect();
        assert_eq!(listed, [Work::After(SECOND, 1), Work::Run('b'), Work::Run('a')]);
    }

    #[test]
    fn listing_the_same_work_twice_owes_it_once() {
        let twice: Owed<char, u8> = Owed::nothing().run('a').after(SECOND, 1).run('a').after(SECOND, 1);
        assert_eq!(twice, Owed::nothing().run('a').after(SECOND, 1));
    }

    #[test]
    fn bulk_work_keeps_the_first_occurrence_even_when_a_long_list_is_out_of_order() {
        let timer = |ticket| Work::After(SECOND, (ticket, false));
        let event_key = |event: &(u8, bool)| Some(*event);
        for count in [8, 24] {
            let opening = Owed::nothing().after(SECOND, (0, false)).run(-0.0_f64);
            let work = (1..count).rev().map(timer).chain([
                Work::Run(0.0),
                Work::After(SECOND, (0, true)),
                timer(0),
                Work::After(2 * SECOND, (0, false)),
                timer(1),
            ]);
            let listed: Vec<_> = opening.with_work_by_timer_key(work, event_key).into_iter().collect();
            let expected: Vec<_> = [timer(0), Work::Run(-0.0)]
                .into_iter()
                .chain((1..count).rev().map(timer))
                .chain([Work::After(SECOND, (0, true)), Work::After(2 * SECOND, (0, false))])
                .collect();
            assert_eq!(listed, expected);
            assert!(matches!(listed[1], Work::Run(value) if value.is_sign_negative()));
        }
    }

    #[test]
    fn work_that_differs_in_anything_is_other_work() {
        let owed: Owed<char, u8> = Owed::nothing().after(SECOND, 1).after(2 * SECOND, 1).after(SECOND, 2);
        assert_eq!(owed.into_iter().count(), 3, "another delay, another event: three timers");
    }
}
