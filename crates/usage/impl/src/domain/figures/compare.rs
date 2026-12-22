//! Whether some usage can be compared with that before it, and how it did.

use serde::Serialize;
use ts_rs::TS;

use super::spans::Spans;
use super::sums::{Measure, Tally};

/// Money is not compared when more than this share of the tokens, the cache
/// reads included, has no known price: the sum may look sure while most of
/// the usage lies outside it.
const COMPARABLE_UNPRICED: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsageComparison")]
pub enum Comparison {
    /// By how much of what it was before: 0.5 is half as much again.
    Changed { by: f64 },
    /// There is none now.
    NoUsage,
    /// It is everything there is.
    NoPriorPeriod,
    /// The ledger begins later than what it would be compared with.
    LedgerTooYoung,
    /// There was none before to be set against.
    NothingBefore,
    /// Too much of either has no known price.
    TooMuchUnpriced,
}

/// What was used in `spans`, `now` in the one and `before` in the prior one,
/// from a ledger whose first row, whoever's, happened at `began`. The first
/// reason not to compare is the answer.
pub fn compare(measure: Measure, spans: &Spans, began: Option<i64>, now: &Tally<'_>, before: &Tally<'_>) -> Comparison {
    if !now.is_used() {
        return Comparison::NoUsage;
    }
    if let Some(why) = nothing_to_compare_with(spans, began) {
        return why;
    }
    let counted = match measure {
        Measure::Spend => before.all().tokens,
        Measure::Tokens => before.tokens(),
    };
    if counted <= 0.0 {
        return Comparison::NothingBefore;
    }
    if measure == Measure::Spend && !(is_priced(now) && is_priced(before)) {
        return Comparison::TooMuchUnpriced;
    }
    match (now.amount(measure), before.amount(measure)) {
        (Some(now), Some(before)) if before > 0.0 => Comparison::Changed { by: (now - before) / before },
        _ => Comparison::NothingBefore,
    }
}

/// Whether the ledger holds all of the time `spans` are compared with, which
/// is asked of its first row, whoever's.
pub fn is_comparable(spans: &Spans, began: Option<i64>) -> bool {
    nothing_to_compare_with(spans, began).is_none()
}

fn nothing_to_compare_with(spans: &Spans, began: Option<i64>) -> Option<Comparison> {
    let Some(prior) = spans.prior else { return Some(Comparison::NoPriorPeriod) };
    began.is_none_or(|began| prior.from < began).then_some(Comparison::LedgerTooYoung)
}

fn is_priced(tally: &Tally<'_>) -> bool {
    let all = tally.all();
    all.cost_usd.is_some() && all.unpriced <= all.tokens * COMPARABLE_UNPRICED
}

#[cfg(test)]
mod tests {
    use super::super::spans::Span;
    use super::super::sums::fixtures::{entry, tokens, unpriced};
    use super::super::sums::Entry;
    use super::*;

    const SPANS: Spans = Spans { current: Span { from: 200, to: 299 }, prior: Some(Span { from: 100, to: 199 }) };

    fn compared(measure: Measure, now: &[Entry], before: &[Entry]) -> Comparison {
        compare(measure, &SPANS, Some(100), &Tally::of(now), &Tally::of(before))
    }

    fn input(count: f64) -> Entry {
        entry(0, "s", tokens(count, 0.0, 0.0, 0.0))
    }

    fn reads(count: f64) -> Entry {
        entry(0, "s", tokens(0.0, 0.0, 0.0, count))
    }

    fn without_price(count: f64) -> Entry {
        unpriced(0, "s", tokens(0.0, 0.0, 0.0, count))
    }

    #[test]
    fn it_tells_by_how_much_of_the_amount_before() {
        assert_eq!(compared(Measure::Tokens, &[input(150.0), reads(900.0)], &[input(100.0)]), Comparison::Changed { by: 0.5 });
        assert_eq!(compared(Measure::Spend, &[input(1_000.0)], &[input(3_000.0), reads(1_000.0)]), Comparison::Changed { by: -0.75 });
        let nothing = entry(0, "s", tokens(0.0, 0.0, 0.0, 0.0));
        for measure in [Measure::Spend, Measure::Tokens] {
            assert_eq!(compared(measure, std::slice::from_ref(&nothing), &[input(1.0)]), Comparison::Changed { by: -1.0 }, "a row without tokens is usage");
        }
    }

    #[test]
    fn the_first_reason_against_it_is_the_answer() {
        let used = [input(10.0)];
        for measure in [Measure::Spend, Measure::Tokens] {
            let of = |spans: &Spans, began, now: &[Entry], before: &[Entry]| compare(measure, spans, began, &Tally::of(now), &Tally::of(before));
            let all = Spans { prior: None, ..SPANS };
            assert_eq!(of(&all, None, &[], &[]), Comparison::NoUsage);
            assert_eq!(of(&SPANS, Some(101), &[], &used), Comparison::NoUsage);
            assert_eq!(of(&all, Some(101), &used, &[]), Comparison::NoPriorPeriod);
            assert_eq!(of(&SPANS, Some(101), &used, &[]), Comparison::LedgerTooYoung);
            assert_eq!(of(&SPANS, Some(100), &used, &[]), Comparison::NothingBefore, "it begins with the ledger");
            assert_eq!(of(&SPANS, Some(100), &used, &used), Comparison::Changed { by: 0.0 });
        }
    }

    #[test]
    fn nothing_but_cache_reads_before_is_nothing_in_tokens() {
        assert_eq!(compared(Measure::Tokens, &[input(1.0)], &[reads(1_000.0)]), Comparison::NothingBefore);
        assert_eq!(compared(Measure::Spend, &[input(1_000.0)], &[reads(1_000.0)]), Comparison::Changed { by: 0.0 });
    }

    #[test]
    fn money_is_not_compared_when_more_than_a_tenth_of_the_tokens_has_no_price() {
        let (whole, tenth) = ([input(100.0)], [input(90.0), without_price(10.0)]);
        let more = [input(89.0), without_price(11.0)];
        assert_eq!(compared(Measure::Spend, &tenth, &whole), Comparison::Changed { by: (0.09 - 0.1) / 0.1 });
        assert!(matches!(compared(Measure::Spend, &whole, &tenth), Comparison::Changed { .. }));
        assert_eq!(compared(Measure::Spend, &more, &whole), Comparison::TooMuchUnpriced);
        assert_eq!(compared(Measure::Spend, &whole, &more), Comparison::TooMuchUnpriced);
        assert_eq!(compared(Measure::Spend, &[without_price(5.0)], &whole), Comparison::TooMuchUnpriced);
        assert_eq!(compared(Measure::Tokens, &[input(50.0), without_price(500.0)], &whole), Comparison::Changed { by: -0.5 }, "tokens need no price");
    }

    #[test]
    fn money_is_not_compared_with_what_cost_nothing() {
        let mut free = input(100.0);
        free.cost = free.cost.map(|cost| super::super::sums::Cost { classes: Default::default(), ..cost });
        assert_eq!(compared(Measure::Spend, &[input(1.0)], std::slice::from_ref(&free)), Comparison::NothingBefore);
        // Too much without a price is said ahead of that, and behind that
        // there was no usage at all.
        assert_eq!(compared(Measure::Spend, &[without_price(1.0)], &[free]), Comparison::TooMuchUnpriced);
        assert_eq!(compared(Measure::Spend, &[without_price(1.0)], &[]), Comparison::NothingBefore);
    }
}
