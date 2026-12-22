//! Tokens as running totals and calls are set against each other. Cache
//! writes are ONE class here: a claude before 2.1.311 counts the hour-long
//! ones among the others, and one that learns the split moves its past from
//! one to the other. How many of them are hour-long stands beside the class,
//! and only says how writes that are booked are split.

use serde::{Deserialize, Serialize};

use crate::domain::model::TokenCounts;

/// No class of it is ever below nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Amount {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    /// Of both durations.
    pub writes: f64,
    /// How many of the writes are hour-long.
    pub hour_long: f64,
    /// A share of the output, reckoned like a class beside the four.
    pub reasoning: f64,
}

impl Amount {
    /// Of a call or a bucket, which hold the two kinds of writes apart.
    pub fn of(counts: &TokenCounts) -> Amount {
        let hour_long = counts.cache_write_1h.unwrap_or(0.0);
        Amount { writes: counts.cache_write.unwrap_or(0.0) + hour_long, hour_long, ..Amount::beside_writes(counts) }
    }

    /// Of a remembered total, whose `cache_write` holds them all.
    pub fn of_total(counts: &TokenCounts) -> Amount {
        let writes = counts.cache_write.unwrap_or(0.0);
        Amount { writes, hour_long: counts.cache_write_1h.unwrap_or(0.0).min(writes), ..Amount::beside_writes(counts) }
    }

    fn beside_writes(counts: &TokenCounts) -> Amount {
        Amount {
            input: counts.input.unwrap_or(0.0),
            output: counts.output.unwrap_or(0.0),
            cache_read: counts.cache_read.unwrap_or(0.0),
            reasoning: counts.reasoning.unwrap_or(0.0),
            ..Amount::default()
        }
    }

    /// As the ledger books it: the kinds of writes apart, and only what there
    /// is.
    pub fn counts(&self) -> TokenCounts {
        let some = |value: f64| (value > 0.0).then_some(value);
        TokenCounts {
            input: some(self.input),
            output: some(self.output),
            cache_read: some(self.cache_read),
            cache_write: some(self.writes - self.hour_long),
            cache_write_1h: some(self.hour_long),
            reasoning: some(self.reasoning),
            total: Some(self.billed()),
        }
    }

    /// The four classes that are paid for.
    pub fn billed(&self) -> f64 {
        self.input + self.output + self.cache_read + self.writes
    }

    /// They, one by one.
    pub fn paid(&self) -> [f64; 4] {
        [self.input, self.output, self.cache_read, self.writes]
    }

    fn classes(&self) -> [f64; 5] {
        [self.input, self.output, self.cache_read, self.writes, self.reasoning]
    }

    fn classes_mut(&mut self) -> [&mut f64; 5] {
        [&mut self.input, &mut self.output, &mut self.cache_read, &mut self.writes, &mut self.reasoning]
    }

    /// Whether it is above `other` in any of the four classes that are paid
    /// for: reasoning and the hour-long share follow, and decide nothing.
    pub fn above(&self, other: &Amount) -> bool {
        self.input > other.input || self.output > other.output || self.cache_read > other.cache_read || self.writes > other.writes
    }

    pub fn plus(mut self, other: &Amount) -> Amount {
        for (class, more) in self.classes_mut().into_iter().zip(other.classes()) {
            *class += more;
        }
        self.hour_long += other.hour_long;
        self
    }

    /// What it holds beyond `other`, class by class.
    pub fn less(mut self, other: &Amount) -> Amount {
        for (class, less) in self.classes_mut().into_iter().zip(other.classes()) {
            *class = (*class - less).max(0.0);
        }
        self.hour_long = (self.hour_long - other.hour_long).clamp(0.0, self.writes);
        self
    }

    /// The same, with so much reasoning, and so many of its writes hour-long.
    pub fn following(self, reasoning: f64, hour_long: f64) -> Amount {
        Amount { reasoning, hour_long: hour_long.min(self.writes), ..self }
    }
}

/// Use up of `pots`, the first ones first, what they hold of `wanted`;
/// answers what that was.
///
/// Of the writes taken as many are hour-long as the pots know of, but at
/// least those `wanted` has no five-minute ones for, and never more than its
/// own hour-long ones: so what is left of it is below nothing in neither
/// kind.
pub fn take(pots: &mut [&mut Amount], wanted: &Amount) -> Amount {
    let mut taken = Amount::default();
    let known: f64 = pots.iter().map(|pot| pot.hour_long).sum();
    for pot in pots.iter_mut() {
        let rest = wanted.less(&taken).classes();
        for ((held, taken), rest) in pot.classes_mut().into_iter().zip(taken.classes_mut()).zip(rest) {
            let part = held.min(rest);
            *held -= part;
            *taken += part;
        }
    }
    let five_minute = wanted.writes - wanted.hour_long;
    taken.hour_long = known.min(taken.writes).max(taken.writes - five_minute).min(wanted.hour_long);
    let mut rest = taken.hour_long;
    for pot in pots.iter_mut() {
        let part = pot.hour_long.min(rest);
        rest -= part;
        pot.hour_long = (pot.hour_long - part).min(pot.writes);
    }
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writes(writes: f64, hour_long: f64) -> Amount {
        Amount { writes, hour_long, ..Amount::default() }
    }

    #[test]
    fn a_totals_writes_hold_the_hour_long_ones_and_a_calls_stand_beside_them() {
        let counts = TokenCounts { cache_write: Some(100.0), cache_write_1h: Some(30.0), ..TokenCounts::default() };
        assert_eq!((Amount::of_total(&counts), Amount::of(&counts)), (writes(100.0, 30.0), writes(130.0, 30.0)));
        let split = Amount::of(&counts).counts();
        assert_eq!((split.cache_write, split.cache_write_1h, split.total), (Some(100.0), Some(30.0), Some(130.0)));
    }

    #[test]
    fn what_is_taken_comes_from_the_first_pots_and_only_once() {
        let of = |input: f64| Amount { input, ..Amount::default() };
        let (mut first, mut second) = (of(60.0), of(40.0));
        for (wanted, taken, left) in [(50.0, 50.0, (10.0, 40.0)), (30.0, 30.0, (0.0, 20.0)), (30.0, 20.0, (0.0, 0.0))] {
            assert_eq!(take(&mut [&mut first, &mut second], &of(wanted)), of(taken));
            assert_eq!((first.input, second.input), left);
        }
    }

    #[test]
    fn of_the_writes_taken_no_more_and_no_fewer_are_hour_long_than_can_be() {
        for (pot, wanted, taken, left, why) in [
            (writes(100.0, 20.0), writes(50.0, 40.0), writes(50.0, 40.0), writes(50.0, 0.0), "at least what the five-minute ones cannot cover"),
            (writes(30.0, 20.0), writes(50.0, 40.0), writes(30.0, 20.0), writes(0.0, 0.0), "as the pot knows them"),
            (writes(100.0, 90.0), writes(50.0, 10.0), writes(50.0, 10.0), writes(50.0, 50.0), "never more than the call's own"),
        ] {
            let mut held = pot;
            let got = take(&mut [&mut held], &wanted);
            assert_eq!((got, held), (taken, left), "{why}");
            let rest = wanted.less(&got);
            assert!(rest.writes >= rest.hour_long && wanted.hour_long - got.hour_long == rest.hour_long, "{why}");
        }
    }
}
