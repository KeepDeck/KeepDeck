//! Days on a person's calendar. A day is a date, not 24 hours: the day the
//! clocks change is an hour longer or shorter, some days have no midnight,
//! and a zone that moved across the date line has skipped one whole. Nor is
//! a clock time one instant: a clock put forward never shows some times, and
//! one set back shows some twice.
//!
//! Every answer is for a zone the caller names; the reader's own is one way
//! to get it (`Zone::reader`). Instants are milliseconds since the epoch.

use std::fmt;

use jiff::civil;
use jiff::tz::{AmbiguousOffset, TimeZone};
use jiff::Timestamp;

/// Where the calendar is read.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone(TimeZone);

impl Zone {
    /// The zone this computer is set to; UTC when it cannot be told. A
    /// changed setting is noticed within minutes, not at once: ask again
    /// for each piece of work rather than keeping the answer.
    pub fn reader() -> Zone {
        Zone(TimeZone::system())
    }

    /// The zone of an IANA name ("Europe/Berlin"); none for a name this
    /// computer does not know.
    pub fn named(name: &str) -> Option<Zone> {
        TimeZone::get(name).ok().map(Zone)
    }
}

/// A date on the calendar, in order of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Day(civil::Date);

/// "2026-12-22".
impl fmt::Display for Day {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(to)
    }
}

/// The days of a week, counted from Monday, which is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Day {
    /// None for a date the calendar does not have.
    pub fn new(year: i16, month: i8, day: i8) -> Option<Day> {
        civil::Date::new(year, month, day).ok().map(Day)
    }

    /// The day written as "2026-12-22"; none for text that names none.
    pub fn read(text: &str) -> Option<Day> {
        let day = Day(text.parse().ok()?);
        // The parser also takes other ways to write one, and a time after it.
        (day.to_string() == text).then_some(day)
    }

    /// The day `at` falls on in `zone`. None for an instant past the years
    /// the calendar covers.
    pub fn of(at: i64, zone: &Zone) -> Option<Day> {
        Some(Day(zone.0.to_datetime(Timestamp::from_millisecond(at).ok()?).date()))
    }

    pub fn year(self) -> i16 {
        self.0.year()
    }

    pub fn month(self) -> i8 {
        self.0.month()
    }

    pub fn day(self) -> i8 {
        self.0.day()
    }

    pub fn weekday(self) -> Weekday {
        match self.0.weekday() {
            civil::Weekday::Monday => Weekday::Monday,
            civil::Weekday::Tuesday => Weekday::Tuesday,
            civil::Weekday::Wednesday => Weekday::Wednesday,
            civil::Weekday::Thursday => Weekday::Thursday,
            civil::Weekday::Friday => Weekday::Friday,
            civil::Weekday::Saturday => Weekday::Saturday,
            civil::Weekday::Sunday => Weekday::Sunday,
        }
    }

    /// The Monday of its week.
    pub fn monday(self) -> Option<Day> {
        self.plus(-(self.weekday() as i32))
    }

    /// The date `days` later, or earlier for a negative count. Counted on
    /// the calendar, so no clock change moves it. None past the years the
    /// calendar covers.
    pub fn plus(self, days: i32) -> Option<Day> {
        self.0.checked_add(jiff::Span::new().try_days(days).ok()?).ok().map(Day)
    }

    /// The instant a clock in `zone` shows `clock` on this day: the first of
    /// two where it shows it twice, or where the clock jumps over it, the
    /// moment it jumps.
    pub fn at(self, clock: Clock, zone: &Zone) -> Option<i64> {
        let shown = zone.0.to_ambiguous_timestamp(self.0.to_datetime(clock.0));
        let jumped = matches!(shown.offset(), AmbiguousOffset::Gap { .. });
        let resolved = shown.compatible().ok()?;
        if !jumped {
            return Some(resolved.as_millisecond());
        }
        // Resolved, a time inside a jump lies as far after the jump as the
        // time was into it. The answer is the jump itself.
        change_up_to(resolved, zone).map(Timestamp::as_millisecond)
    }

    /// The day's first moment in `zone`: its midnight, as [`Day::at`] finds
    /// it. A day the zone skipped whole begins where the next one does, so it
    /// lasts no time.
    pub fn begins(self, zone: &Zone) -> Option<i64> {
        self.at(Clock(civil::Time::midnight()), zone)
    }

    /// The day's first moment in UTC, which no computer has to be asked for.
    pub fn begins_in_utc(self) -> Option<i64> {
        self.begins(&Zone(TimeZone::UTC))
    }
}

/// A time of day, as a clock shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Clock(civil::Time);

impl Clock {
    /// None for a time no clock shows.
    pub fn new(hour: i8, minute: i8) -> Option<Clock> {
        civil::Time::new(hour, minute, 0, 0).ok().map(Clock)
    }

    /// What a clock in `zone` shows at `at`.
    pub fn of(at: i64, zone: &Zone) -> Option<Clock> {
        Some(Clock(zone.0.to_datetime(Timestamp::from_millisecond(at).ok()?).time()))
    }

    /// While a clock in `zone` shows at `at` what it had shown before it was
    /// set back: the day and time it had come to by then. None when it shows
    /// its time for the first time.
    pub fn had_come_to(at: i64, zone: &Zone) -> Option<(Day, Clock)> {
        let at = Timestamp::from_millisecond(at).ok()?;
        let reached = set_back_from(at, zone)?;
        (zone.0.to_datetime(at) < reached).then(|| (Day(reached.date()), Clock(reached.time())))
    }
}

/// An hour as a clock shows it. Where the clock is set back it shows some
/// hours twice, and each is an hour of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hour {
    pub day: Day,
    /// 0 to 23.
    pub hour: i8,
    /// The clock shows it for the second time.
    pub again: bool,
}

impl Hour {
    /// The hour `at` falls in.
    pub fn of(at: i64, zone: &Zone) -> Option<Hour> {
        let at = Timestamp::from_millisecond(at).ok()?;
        let shown = zone.0.to_datetime(at);
        let began = shown.date().at(shown.hour(), 0, 0, 0);
        let again = set_back_from(at, zone).is_some_and(|reached| began < reached);
        Some(Hour { day: Day(shown.date()), hour: shown.hour(), again })
    }

    /// The first moment after `at` that falls in another hour: the clock's
    /// next full hour, or the moment the clock is changed to another one
    /// before that.
    pub fn after(at: i64, zone: &Zone) -> Option<i64> {
        let hour = Hour::of(at, zone)?;
        let mut from = Timestamp::from_millisecond(at).ok()?;
        loop {
            let shown = zone.0.to_datetime(from);
            let into = i64::from(shown.minute()) * 60_000 + i64::from(shown.second()) * 1_000 + i64::from(shown.millisecond());
            let full = from.as_millisecond() + 3_600_000 - into;
            match zone.0.following(from).next().map(|change| change.timestamp()) {
                Some(change) if change.as_millisecond() < full => {
                    if Hour::of(change.as_millisecond(), zone)? != hour {
                        return Some(change.as_millisecond());
                    }
                    from = change;
                }
                _ => return Some(full),
            }
        }
    }
}

const INSTANT: jiff::SignedDuration = jiff::SignedDuration::from_nanos(1);

/// The last change of the zone's clock up to and including `at`.
fn change_up_to(at: Timestamp, zone: &Zone) -> Option<Timestamp> {
    zone.0.preceding(at.checked_add(INSTANT).ok()?).next().map(|change| change.timestamp())
}

/// What the clock had come to when it was last changed before `at`, if that
/// change set it back.
fn set_back_from(at: Timestamp, zone: &Zone) -> Option<civil::DateTime> {
    let change = change_up_to(at, zone)?;
    let before = zone.0.to_offset(change.checked_sub(INSTANT).ok()?);
    (before > zone.0.to_offset(change)).then(|| before.to_datetime(change))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;

    fn zone(name: &str) -> Zone {
        Zone::named(name).unwrap()
    }

    fn day(year: i16, month: i8, day: i8) -> Day {
        Day::new(year, month, day).unwrap()
    }

    /// An instant written in UTC.
    fn utc(text: &str) -> i64 {
        text.parse::<Timestamp>().unwrap().as_millisecond()
    }

    fn hours_in(of: Day, zone: &Zone) -> i64 {
        (of.plus(1).unwrap().begins(zone).unwrap() - of.begins(zone).unwrap()) / HOUR
    }

    /// The day begins at `begins`, and the instant before belongs to
    /// `before`: the two questions agree at the border.
    fn border(of: Day, before: Day, begins: &str, zone: &Zone) {
        let at = utc(begins);
        assert_eq!(of.begins(zone), Some(at), "{of:?}");
        assert_eq!(Day::of(at, zone), Some(of));
        assert_eq!(Day::of(at - 1, zone), Some(before));
    }

    #[test]
    fn a_day_is_read_as_it_is_written_and_no_other_way() {
        assert_eq!(Day::read("2026-12-22"), Some(day(2026, 12, 22)));
        assert_eq!(Day::read(&day(2026, 3, 1).to_string()), Some(day(2026, 3, 1)));
        for text in ["", "2026-02-29", "20261222", "2026-12-22T10:00:00", " 2026-12-22", "22.12.2026"] {
            assert_eq!(Day::read(text), None, "{text:?}");
        }
    }

    #[test]
    fn a_day_begins_in_utc_wherever_its_reader_is() {
        assert_eq!(day(1970, 1, 2).begins_in_utc(), Some(24 * HOUR));
        assert_eq!(day(2026, 9, 11).begins_in_utc(), Some("2026-09-11T00:00:00Z".parse::<Timestamp>().unwrap().as_millisecond()));
    }

    #[test]
    fn a_week_begins_with_its_monday_also_across_a_new_year() {
        let monday = day(2026, 12, 28);
        for days in 0..7 {
            assert_eq!(monday.plus(days).unwrap().monday(), Some(monday), "{days}");
        }
        assert_eq!(day(2027, 1, 4).monday(), Some(day(2027, 1, 4)));
        assert_eq!(day(2026, 12, 27).monday(), Some(day(2026, 12, 21)));
    }

    #[test]
    fn the_same_instant_is_another_day_in_another_zone() {
        let at = utc("2026-12-22T23:30:00Z");
        assert_eq!(Day::of(at, &zone("UTC")), Some(day(2026, 12, 22)));
        assert_eq!(Day::of(at, &zone("Europe/Berlin")), Some(day(2026, 12, 23)));
        assert_eq!(Day::of(at, &zone("America/New_York")), Some(day(2026, 12, 22)));
        border(day(2026, 12, 23), day(2026, 12, 22), "2026-12-22T23:00:00Z", &zone("Europe/Berlin"));
    }

    #[test]
    fn the_days_the_clocks_change_are_an_hour_shorter_and_an_hour_longer() {
        let berlin = zone("Europe/Berlin");
        border(day(2026, 3, 29), day(2026, 3, 28), "2026-03-28T23:00:00Z", &berlin);
        assert_eq!(hours_in(day(2026, 3, 29), &berlin), 23);
        border(day(2026, 10, 25), day(2026, 10, 24), "2026-10-24T22:00:00Z", &berlin);
        assert_eq!(hours_in(day(2026, 10, 25), &berlin), 25);
        let new_york = zone("America/New_York");
        assert_eq!(hours_in(day(2026, 3, 8), &new_york), 23);
        assert_eq!(hours_in(day(2026, 11, 1), &new_york), 25);
        assert_eq!(hours_in(day(2026, 11, 2), &new_york), 24);
        // Of the hour shown twice, both belong to the day.
        assert_eq!(Day::of(utc("2026-10-25T00:30:00Z"), &berlin), Some(day(2026, 10, 25)));
        assert_eq!(Day::of(utc("2026-10-25T01:30:00Z"), &berlin), Some(day(2026, 10, 25)));
    }

    #[test]
    fn a_day_without_a_midnight_begins_when_the_clock_jumps_over_it() {
        // 00:00 became 01:00.
        let sao_paulo = zone("America/Sao_Paulo");
        border(day(2018, 11, 4), day(2018, 11, 3), "2018-11-04T03:00:00Z", &sao_paulo);
        assert_eq!(hours_in(day(2018, 11, 4), &sao_paulo), 23);
        // 23:30 became 00:30: midnight was half an hour into the jump.
        border(day(1919, 3, 31), day(1919, 3, 30), "1919-03-31T04:30:00Z", &zone("America/Toronto"));
    }

    #[test]
    fn a_midnight_shown_twice_begins_the_day_the_first_time() {
        // 01:00 became 00:00.
        let havana = zone("America/Havana");
        border(day(2025, 11, 2), day(2025, 11, 1), "2025-11-02T04:00:00Z", &havana);
        assert_eq!(hours_in(day(2025, 11, 2), &havana), 25);
    }

    #[test]
    fn a_day_the_zone_skipped_lasts_no_time() {
        // Samoa went from the end of 29 December to 31 December.
        let apia = zone("Pacific/Apia");
        border(day(2011, 12, 31), day(2011, 12, 29), "2011-12-30T10:00:00Z", &apia);
        assert_eq!(day(2011, 12, 30).begins(&apia), day(2011, 12, 31).begins(&apia));
        assert_eq!(hours_in(day(2011, 12, 29), &apia), 24);
    }

    #[test]
    fn days_are_added_on_the_calendar_and_know_their_weekday() {
        assert_eq!(day(2026, 12, 31).plus(1), Some(day(2027, 1, 1)));
        assert_eq!(day(2028, 3, 1).plus(-1), Some(day(2028, 2, 29)));
        assert_eq!(day(2026, 12, 22).plus(0), Some(day(2026, 12, 22)));
        assert_eq!(day(9999, 12, 31).plus(1), None);
        let week: Vec<Weekday> = (0..7).map(|n| day(2026, 12, 21).plus(n).unwrap().weekday()).collect();
        use Weekday::*;
        assert_eq!(week, [Monday, Tuesday, Wednesday, Thursday, Friday, Saturday, Sunday]);
        assert!(day(2026, 12, 31) < day(2027, 1, 1), "in order of time");
        assert_eq!((day(2026, 12, 22).year(), day(2026, 12, 22).month(), day(2026, 12, 22).day()), (2026, 12, 22));
        assert_eq!(day(2026, 3, 5).to_string(), "2026-03-05");
    }

    fn clock(hour: i8, minute: i8) -> Clock {
        Clock::new(hour, minute).unwrap()
    }

    /// Every hour from the first moment of the day to its last.
    fn hours_of(of: Day, zone: &Zone) -> Vec<(i8, bool)> {
        let mut at = of.begins(zone).unwrap();
        let end = of.plus(1).unwrap().begins(zone).unwrap();
        let mut hours = Vec::new();
        while at < end {
            let hour = Hour::of(at, zone).unwrap();
            assert_eq!(hour.day, of);
            hours.push((hour.hour, hour.again));
            let next = Hour::after(at, zone).unwrap();
            assert_eq!(Hour::of(next - 1, zone), Some(hour), "it is the same hour to its last moment");
            at = next;
        }
        assert_eq!(at, end);
        hours
    }

    #[test]
    fn a_clock_time_is_found_on_its_day() {
        let berlin = zone("Europe/Berlin");
        assert_eq!(day(2026, 12, 22).at(clock(14, 50), &berlin), Some(utc("2026-12-22T13:50:00Z")));
        assert_eq!(day(2026, 7, 22).at(clock(14, 50), &berlin), Some(utc("2026-07-22T12:50:00Z")));
        let at = utc("2026-12-22T13:50:07.123Z");
        assert_eq!(day(2026, 12, 21).at(Clock::of(at, &berlin).unwrap(), &berlin), Some(at - 24 * HOUR), "to the millisecond");
    }

    #[test]
    fn a_time_the_clock_jumps_over_is_the_moment_it_jumps() {
        let berlin = zone("Europe/Berlin");
        let jump = Some(utc("2026-03-29T01:00:00Z"));
        for (hour, minute) in [(2, 0), (2, 30), (2, 59), (3, 0)] {
            assert_eq!(day(2026, 3, 29).at(clock(hour, minute), &berlin), jump, "{hour}:{minute}");
        }
        assert_eq!(day(2026, 3, 29).at(clock(1, 59), &berlin), jump.map(|at| at - MINUTE));
        // By half an hour: 02:00 became 02:30.
        let lord_howe = zone("Australia/Lord_Howe");
        let jump = Some(utc("2026-10-03T15:30:00Z"));
        assert_eq!(day(2026, 10, 4).at(clock(2, 10), &lord_howe), jump);
        assert_eq!(day(2026, 10, 4).at(clock(2, 30), &lord_howe), jump);
        assert_eq!(day(2026, 10, 4).at(clock(2, 40), &lord_howe), jump.map(|at| at + 10 * MINUTE));
    }

    #[test]
    fn a_time_shown_twice_is_the_first_of_the_two() {
        let berlin = zone("Europe/Berlin");
        assert_eq!(day(2026, 10, 25).at(clock(2, 30), &berlin), Some(utc("2026-10-25T00:30:00Z")));
        assert_eq!(day(2026, 10, 25).at(clock(3, 0), &berlin), Some(utc("2026-10-25T02:00:00Z")));
        // By half an hour: 02:00 became 01:30.
        let lord_howe = zone("Australia/Lord_Howe");
        assert_eq!(day(2026, 4, 5).at(clock(1, 45), &lord_howe), Some(utc("2026-04-04T14:45:00Z")));
        assert_eq!(day(2026, 4, 5).at(clock(2, 0), &lord_howe), Some(utc("2026-04-04T15:30:00Z")));
    }

    #[test]
    fn a_clock_that_was_set_back_knows_what_it_had_come_to() {
        let berlin = zone("Europe/Berlin");
        let three = Some((day(2026, 10, 25), clock(3, 0)));
        for (at, had) in [
            ("2026-10-25T00:59:59.999Z", None),
            ("2026-10-25T01:00:00Z", three),
            ("2026-10-25T01:59:59.999Z", three),
            ("2026-10-25T02:00:00Z", None),
            ("2026-03-29T01:00:00Z", None),
        ] {
            assert_eq!(Clock::had_come_to(utc(at), &berlin), had, "{at}");
        }
        let lord_howe = zone("Australia/Lord_Howe");
        assert_eq!(Clock::had_come_to(utc("2026-04-04T15:10:00Z"), &lord_howe), Some((day(2026, 4, 5), clock(2, 0))));
        assert_eq!(Clock::had_come_to(utc("2026-04-04T15:30:00Z"), &lord_howe), None);
        // Midnight became 23:00: it had come to the next day.
        let sao_paulo = zone("America/Sao_Paulo");
        assert_eq!(Clock::had_come_to(utc("2018-02-18T02:30:00Z"), &sao_paulo), Some((day(2018, 2, 18), clock(0, 0))));
        // By two hours: 03:00 became 01:00.
        let troll = zone("Antarctica/Troll");
        assert_eq!(Clock::had_come_to(utc("2026-10-25T01:10:00Z"), &troll), Some((day(2026, 10, 25), clock(3, 0))));
        assert_eq!(Clock::had_come_to(utc("2026-10-25T01:10:00Z"), &zone("UTC")), None);
    }

    #[test]
    fn an_hour_shown_twice_is_two_and_a_skipped_one_is_none() {
        let once = |hours: std::ops::Range<i8>| hours.map(|hour| (hour, false)).collect::<Vec<_>>();
        let berlin = zone("Europe/Berlin");
        assert_eq!(hours_of(day(2026, 12, 22), &berlin), once(0..24));
        assert_eq!(hours_of(day(2026, 3, 29), &berlin), [once(0..2), once(3..24)].concat());
        assert_eq!(hours_of(day(2026, 10, 25), &berlin), [once(0..3), vec![(2, true)], once(3..24)].concat());
        // Half an hour of it is an hour of its own too.
        let lord_howe = zone("Australia/Lord_Howe");
        assert_eq!(hours_of(day(2026, 4, 5), &lord_howe), [once(0..2), vec![(1, true)], once(2..24)].concat());
        assert_eq!(hours_of(day(2026, 10, 4), &lord_howe), once(0..24));
        assert_eq!(Hour::after(utc("2026-10-03T15:29:00Z"), &lord_howe), Some(utc("2026-10-03T15:30:00Z")), "from 01:59 to 02:30");
        // A zone half an hour off has its full hours on its own clock.
        assert_eq!(Hour::after(utc("2026-12-22T10:00:00Z"), &zone("Asia/Kolkata")), Some(utc("2026-12-22T10:30:00Z")));
    }

    #[test]
    fn what_the_calendar_does_not_have_is_no_answer() {
        assert_eq!(Day::new(2026, 2, 29), None);
        assert_eq!(Zone::named("Europe/Atlantis"), None);
        assert_eq!(Day::of(i64::MAX, &zone("UTC")), None);
        assert_eq!(Clock::new(24, 0), None);
        assert!(Day::of(0, &Zone::reader()).is_some(), "the reader's zone is always one");
    }
}
