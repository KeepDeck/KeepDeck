//! Usage step by step on the reader's calendar, without a gap: a quiet step
//! is there and holds nothing.
//!
//! A step begins at an instant, and a row lies in the last one that has
//! begun by then. So an hour the clock shows twice is two steps, and one it
//! skips is none.

use std::collections::BTreeMap;

use keepdeck_calendar::{Day, Hour, Zone};

use super::ask::{AgentAmount, Step, StepHour, StepSum};
use super::spans::{Date, Span};
use super::sums::{Entry, Measure, Tally};

/// A step, and what was used in it.
pub struct Begun<'a> {
    pub from: i64,
    pub day: Day,
    /// None for a whole day.
    pub hour: Option<StepHour>,
    pub whole: Tally<'a>,
    pub agents: BTreeMap<&'a str, Tally<'a>>,
}

/// `entries`, all of them in `span`, step by step. None past the years the
/// calendar covers.
pub fn timeline<'a>(step: Step, span: Span, measure: Measure, entries: impl Iterator<Item = &'a Entry>, zone: &Zone) -> Option<Vec<StepSum>> {
    let told = |step: Begun| {
        StepSum { day: Date(step.day), hour: step.hour, sum: step.whole.sum(), agents: AgentAmount::each(&step.agents, measure) }
    };
    Some(filled(step, span, entries, zone)?.into_iter().map(told).collect())
}

/// The steps of `span`, each with those of `entries` that lie in it.
pub fn filled<'a>(step: Step, span: Span, entries: impl Iterator<Item = &'a Entry>, zone: &Zone) -> Option<Vec<Begun<'a>>> {
    let mut steps = match step {
        Step::Day => days(span, zone)?,
        Step::Hour => hours(span, zone)?,
    };
    for entry in entries {
        let at = steps.partition_point(|step| step.from <= entry.at).saturating_sub(1);
        if let Some(step) = steps.get_mut(at) {
            step.whole.add(entry);
            step.agents.entry(&entry.session.agent).or_default().add(entry);
        }
    }
    Some(steps)
}

fn begun<'a>(from: i64, day: Day, hour: Option<StepHour>) -> Begun<'a> {
    Begun { from, day, hour, whole: Tally::default(), agents: BTreeMap::new() }
}

fn days<'a>(span: Span, zone: &Zone) -> Option<Vec<Begun<'a>>> {
    let (mut day, last) = (Day::of(span.from, zone)?, Day::of(span.to, zone)?);
    let mut steps = vec![begun(day.begins(zone)?, day, None)];
    while day < last {
        day = day.plus(1)?;
        steps.push(begun(day.begins(zone)?, day, None));
    }
    Some(steps)
}

fn hours<'a>(span: Span, zone: &Zone) -> Option<Vec<Begun<'a>>> {
    let (mut from, mut steps) = (span.from, Vec::new());
    while from <= span.to {
        let Hour { day, hour, again } = Hour::of(from, zone)?;
        steps.push(begun(from, day, Some(StepHour { hour, again })));
        from = Hour::after(from, zone)?;
    }
    Some(steps)
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{agent, entry, tokens, unpriced};
    use super::*;
    use keepdeck_calendar::Clock;

    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;

    fn berlin() -> Zone {
        Zone::named("Europe/Berlin").unwrap()
    }

    fn at(day: (i16, i8, i8), hour: i8, minute: i8) -> i64 {
        let (year, month, day) = day;
        Day::new(year, month, day).unwrap().at(Clock::new(hour, minute).unwrap(), &berlin()).unwrap()
    }

    fn used(at: i64, count: f64) -> Entry {
        entry(at, "s", tokens(count, 0.0, 0.0, 0.0))
    }

    fn steps(step: Step, from: i64, to: i64, entries: &[Entry]) -> Vec<StepSum> {
        timeline(step, Span { from, to }, Measure::Tokens, entries.iter(), &berlin()).unwrap()
    }

    /// Of the hours with usage, the clock's hour, whether it is the second of
    /// its name, and the tokens.
    fn busy(steps: &[StepSum]) -> Vec<(i8, bool, f64)> {
        let busy = steps.iter().filter(|step| step.sum.tokens > 0.0);
        busy.map(|step| step.hour.map(|hour| (hour.hour, hour.again, step.sum.tokens)).unwrap()).collect()
    }

    #[test]
    fn an_hour_shown_twice_is_two_steps_and_one_that_is_skipped_is_none() {
        let back = (2026, 10, 25);
        let two = at(back, 2, 0);
        let rows = [used(two - 1, 1.0), used(two, 2.0), used(two + HOUR, 4.0), used(two + 2 * HOUR - 1, 8.0), used(two + 2 * HOUR, 16.0)];
        let all = steps(Step::Hour, at(back, 0, 0), at(back, 23, 59), &rows);
        assert_eq!((all.len(), busy(&all)), (25, vec![(1, false, 1.0), (2, false, 2.0), (2, true, 12.0), (3, false, 16.0)]));

        let on = (2027, 3, 28);
        let three = at(on, 3, 0);
        let all = steps(Step::Hour, at(on, 0, 0), at(on, 23, 59), &[used(three - 1, 1.0), used(three, 2.0)]);
        assert_eq!((all.len(), busy(&all)), (23, vec![(1, false, 1.0), (3, false, 2.0)]));
    }

    #[test]
    fn a_quiet_step_is_there_with_nothing_in_it() {
        let (first, now) = ((2026, 10, 24), at((2026, 10, 27), 9, 30));
        let rows = [used(at(first, 23, 59), 1.0), used(at((2026, 10, 25), 0, 0), 2.0), used(now, 4.0)];
        let days = steps(Step::Day, at(first, 13, 0), now, &rows);
        let told: Vec<_> = days.iter().map(|step| (step.day.0.day(), step.hour, step.sum.tokens, step.agents.len())).collect();
        assert_eq!(told, [(24, None, 1.0, 1), (25, None, 2.0, 1), (26, None, 0.0, 0), (27, None, 4.0, 1)]);
        assert_eq!((days[2].sum.all.cost_usd, days[2].sum.sessions), (Some(0.0), 0));
        assert_eq!(steps(Step::Hour, at((2026, 10, 27), 0, 0), now, &[]).len(), 10, "up to the hour of now");
    }

    #[test]
    fn an_agent_without_a_price_has_no_amount_in_money_there() {
        let day = (2026, 12, 22);
        let new = |at| agent("codex", unpriced(at, "s", tokens(5.0, 0.0, 0.0, 0.0)));
        let rows = [used(at(day, 1, 0), 1_000.0), new(at(day, 1, 0)), agent("codex", used(at(day, 2, 0), 2_000.0)), new(at(day, 2, 0))];
        let amounts = |measure| {
            let steps = timeline(Step::Hour, Span { from: at(day, 1, 0), to: at(day, 2, 0) }, measure, rows.iter(), &berlin()).unwrap();
            steps.into_iter().map(|step| step.agents.into_iter().map(|of| (of.agent, of.amount)).collect::<Vec<_>>()).collect::<Vec<_>>()
        };
        let of = |agent: &str, amount| (agent.to_string(), amount);
        assert_eq!(amounts(Measure::Spend), [vec![of("claude", Some(1.0)), of("codex", None)], vec![of("codex", Some(2.0))]]);
        assert_eq!(amounts(Measure::Tokens), [vec![of("claude", Some(1_000.0)), of("codex", Some(5.0))], vec![of("codex", Some(2_005.0))]]);
    }
}
