//! The streak: on how many days in a row, up to now, an agent was used.

use keepdeck_calendar::{Day, Zone};

use super::sums::Entry;

/// A day counts by a row of the ledger or by a report, `reports` in the order
/// they happened; one later than `now` counts for none. An unused today does
/// not end the streak: it is not over. None past the years the calendar
/// covers.
pub fn streak(rows: &[Entry], reports: &[i64], now: i64, zone: &Zone) -> Option<u32> {
    let is_used = |day: Day| -> Option<bool> {
        let (from, to) = (day.begins(zone)?, day.plus(1)?.begins(zone)?.min(now + 1));
        let row = rows.get(rows.partition_point(|row| row.at < from)).map(|row| row.at);
        let report = reports.get(reports.partition_point(|at| *at < from)).copied();
        Some([row, report].into_iter().flatten().any(|at| at < to))
    };
    let today = Day::of(now, zone)?;
    let mut day = if is_used(today)? { today } else { today.plus(-1)? };
    let mut days = 0;
    while is_used(day)? {
        days += 1;
        day = day.plus(-1)?;
    }
    Some(days)
}

#[cfg(test)]
mod tests {
    use super::super::sums::fixtures::{entry, tokens};
    use super::*;
    use keepdeck_calendar::Clock;

    fn zone(name: &str) -> Zone {
        Zone::named(name).unwrap()
    }

    /// In December 2026, by a clock in UTC.
    fn at(day: i8, hour: i8, minute: i8) -> i64 {
        Day::new(2026, 12, day).unwrap().at(Clock::new(hour, minute).unwrap(), &zone("UTC")).unwrap()
    }

    fn rows(at: &[i64]) -> Vec<Entry> {
        at.iter().map(|at| entry(*at, "s", tokens(1.0, 0.0, 0.0, 0.0))).collect()
    }

    fn days(booked: &[i64], reports: &[i64], now: i64) -> u32 {
        streak(&rows(booked), reports, now, &zone("UTC")).unwrap()
    }

    #[test]
    fn it_counts_back_from_today_over_rows_and_reports_alike() {
        let booked = [at(17, 9, 0), at(19, 9, 0), at(19, 10, 0), at(21, 9, 0)];
        assert_eq!(days(&booked, &[at(20, 9, 0), at(22, 9, 0)], at(22, 14, 0)), 4);
        assert_eq!(days(&booked, &[], at(22, 14, 0)), 1);
        assert_eq!(days(&[], &[], at(22, 14, 0)), 0);
    }

    #[test]
    fn an_unused_today_does_not_end_it_and_an_unused_yesterday_does() {
        let booked = [at(20, 9, 0), at(21, 23, 59)];
        assert_eq!(days(&booked, &[], at(22, 23, 59)), 2);
        assert_eq!(days(&booked, &[], at(23, 0, 0)), 0);
    }

    #[test]
    fn what_is_dated_ahead_of_the_clock_counts_for_no_day_and_hides_none() {
        let now = at(22, 14, 0);
        assert_eq!(days(&[at(22, 14, 1), at(23, 9, 0)], &[], now), 0);
        assert_eq!(days(&[at(22, 13, 0), at(22, 15, 0)], &[], now), 1);
        assert_eq!(days(&[], &[now], now), 1);
    }

    /// Usage late on the day before the short one, and early on the long one:
    /// days of 24 hours counted back from today would miss it.
    #[test]
    fn a_day_the_clocks_change_is_one_like_any_other() {
        let zone = zone("America/New_York");
        for (month, day, hour, hours) in [(3, 8, 23, 23), (11, 1, 0, 25)] {
            let changed = Day::new(2026, month, day).unwrap();
            let begins = |later: i32| changed.plus(later).unwrap().begins(&zone).unwrap();
            assert_eq!(begins(1) - begins(0), hours * 3_600_000);
            let on = |later: i32, hour, minute| changed.plus(later).unwrap().at(Clock::new(hour, minute).unwrap(), &zone).unwrap();
            let booked = rows(&[on(-1, hour, 30), on(0, hour, 30), on(1, hour, 30)]);
            assert_eq!(streak(&booked, &[], on(1, 23, 45), &zone), Some(3), "{changed}");
        }
    }

    /// Half past midnight in Moscow is still yesterday in UTC.
    #[test]
    fn its_days_are_the_reader_s() {
        let booked = rows(&[at(20, 10, 0), at(20, 21, 30), at(21, 21, 30)]);
        let now = at(21, 22, 0);
        assert_eq!(streak(&booked, &[], now, &zone("Europe/Moscow")), Some(3));
        assert_eq!(streak(&booked, &[], now, &zone("UTC")), Some(2));
    }
}
