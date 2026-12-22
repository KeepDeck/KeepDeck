//! How usage lies over the days of the week and the hours of the day, as the
//! reader's calendar and clock show them, and the day with the most of it.
//!
//! An hour the clock shows twice is one hour here: what counts is what the
//! clock showed.

use std::collections::BTreeMap;

use keepdeck_calendar::{Day, Hour, Zone};

use super::ask::{BusiestDay, Rhythm};
use super::spans::Date;
use super::sums::{Entry, Measure, Tally};

const WEEKDAYS: usize = 7;
const HOURS: usize = 24;

/// None past the years the calendar covers.
pub fn rhythm<'a>(measure: Measure, entries: impl Iterator<Item = &'a Entry>, zone: &Zone) -> Option<Rhythm> {
    let mut weekdays = vec![Tally::default(); WEEKDAYS];
    let mut hours = vec![Tally::default(); HOURS];
    let mut days = BTreeMap::<Day, Tally>::new();
    for entry in entries {
        let Hour { day, hour, .. } = Hour::of(entry.at, zone)?;
        weekdays.get_mut(day.weekday() as usize)?.add(entry);
        hours.get_mut(usize::try_from(hour).ok()?)?.add(entry);
        days.entry(day).or_default().add(entry);
    }
    let sums = |tallies: Vec<Tally>| tallies.iter().map(Tally::sum).collect();
    Some(Rhythm { weekdays: sums(weekdays), hours: sums(hours), busiest: busiest(measure, &days) })
}

/// Of equal ones the earlier.
fn busiest(measure: Measure, days: &BTreeMap<Day, Tally<'_>>) -> Option<BusiestDay> {
    let used = days.iter().filter(|(_, tally)| tally.amount(measure).is_some_and(|amount| amount > 0.0));
    // The last of the greatest is taken, and so the days go backwards.
    let (day, tally) = used.rev().max_by(|(_, a), (_, b)| a.rank(measure).total_cmp(&b.rank(measure)))?;
    Some(BusiestDay { day: Date(*day), sum: tally.sum() })
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{entry, tokens, unpriced};
    use super::*;
    use keepdeck_calendar::Clock;

    const HOUR: i64 = 60 * 60_000;

    fn berlin() -> Zone {
        Zone::named("Europe/Berlin").unwrap()
    }

    fn at(month: i8, day: i8, hour: i8, minute: i8) -> i64 {
        Day::new(2026, month, day).unwrap().at(Clock::new(hour, minute).unwrap(), &berlin()).unwrap()
    }

    fn used(at: i64, count: f64) -> Entry {
        entry(at, "s", tokens(count, 0.0, 0.0, 0.0))
    }

    fn of(measure: Measure, rows: &[Entry]) -> Rhythm {
        rhythm(measure, rows.iter(), &berlin()).unwrap()
    }

    fn busy(sums: &[super::super::sums::Sum]) -> Vec<(usize, f64)> {
        sums.iter().enumerate().filter(|(_, sum)| sum.tokens > 0.0).map(|(at, sum)| (at, sum.tokens)).collect()
    }

    fn most(measure: Measure, rows: &[Entry]) -> Option<(i8, f64)> {
        of(measure, rows).busiest.map(|busiest| (busiest.day.0.day(), busiest.sum.tokens))
    }

    #[test]
    fn a_week_has_seven_days_from_monday_and_a_day_its_hours_also_those_without_usage() {
        // Monday and Tuesday; the rest of the week is still to come.
        let rhythm = of(Measure::Tokens, &[used(at(12, 21, 0, 0), 1.0), used(at(12, 21, 23, 59), 2.0), used(at(12, 22, 9, 30), 4.0)]);
        assert_eq!((rhythm.weekdays.len(), rhythm.hours.len()), (7, 24));
        assert_eq!(busy(&rhythm.weekdays), [(0, 3.0), (1, 4.0)]);
        assert_eq!(busy(&rhythm.hours), [(0, 1.0), (9, 4.0), (23, 2.0)]);
        assert_eq!((rhythm.weekdays[6].all.cost_usd, rhythm.weekdays[6].sessions), (Some(0.0), 0));
        assert_eq!(busy(&of(Measure::Tokens, &[used(at(12, 27, 9, 0), 5.0)]).weekdays), [(6, 5.0)], "Sunday is the last");
    }

    #[test]
    fn an_hour_the_clock_shows_twice_is_one_with_what_was_used_in_both() {
        let two = at(10, 25, 2, 30);
        let rhythm = of(Measure::Tokens, &[used(two, 1.0), used(two + HOUR, 2.0), used(two + 2 * HOUR, 4.0)]);
        assert_eq!(busy(&rhythm.hours), [(2, 3.0), (3, 4.0)]);
        assert_eq!(busy(&rhythm.weekdays), [(6, 7.0)]);
    }

    #[test]
    fn the_busiest_day_has_the_most_in_the_measure_asked_for() {
        let rows = [used(at(12, 21, 9, 0), 1_000.0), used(at(12, 22, 9, 0), 900.0), unpriced(at(12, 22, 10, 0), "s", tokens(500.0, 0.0, 0.0, 0.0))];
        assert_eq!(most(Measure::Spend, &rows), Some((21, 1_000.0)));
        assert_eq!(most(Measure::Tokens, &rows), Some((22, 1_400.0)), "with its whole sum");
    }

    #[test]
    fn of_equal_days_the_earlier_is_the_busiest() {
        let day = |day, parts: &[f64]| parts.iter().map(|part| used(at(12, day, 9, 0), *part)).collect::<Vec<_>>();
        assert_eq!(most(Measure::Tokens, &[day(21, &[1.0]), day(22, &[5.0]), day(23, &[5.0])].concat()), Some((22, 5.0)));
        // The same money, added up otherwise: its last digits differ.
        let (whole, parts) = ([0.6 * 1_000.0], [100.0, 200.0, 300.0]);
        let cost = |rows: &[Entry]| Tally::of(rows).amount(Measure::Spend).unwrap();
        assert!(cost(&day(22, &parts)) > cost(&day(21, &whole)), "or this test says nothing");
        assert_eq!(most(Measure::Spend, &[day(21, &whole), day(22, &parts)].concat()), Some((21, 600.0)));
    }

    #[test]
    fn without_an_amount_no_day_is_the_busiest() {
        let new = [unpriced(at(12, 21, 9, 0), "s", tokens(5.0, 0.0, 0.0, 0.0))];
        assert_eq!((most(Measure::Spend, &new), most(Measure::Tokens, &new)), (None, Some((21, 5.0))));
        assert_eq!(most(Measure::Tokens, &[used(at(12, 21, 9, 0), 0.0)]), None);
        assert_eq!(most(Measure::Tokens, &[]), None);
    }
}
