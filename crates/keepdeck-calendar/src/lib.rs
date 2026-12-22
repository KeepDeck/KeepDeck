//! Days on a person's calendar. A day is a date, not 24 hours: the day the
//! clocks change is an hour longer or shorter, some days have no midnight,
//! and a zone that moved across the date line has skipped one whole.
//!
//! Every answer is for a zone the caller names; the reader's own is one way
//! to get it (`Zone::reader`). Instants are milliseconds since the epoch.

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

/// The days of a week.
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

    /// The date `days` later, or earlier for a negative count. Counted on
    /// the calendar, so no clock change moves it. None past the years the
    /// calendar covers.
    pub fn plus(self, days: i32) -> Option<Day> {
        self.0.checked_add(jiff::Span::new().try_days(days).ok()?).ok().map(Day)
    }

    /// The day's first moment in `zone`: midnight, the first of two where
    /// the clock shows it twice, or where the clock jumps over midnight,
    /// the moment it jumps. A day the zone skipped whole begins where the
    /// next one does, so it lasts no time.
    pub fn begins(self, zone: &Zone) -> Option<i64> {
        let midnight = zone.0.to_ambiguous_timestamp(self.0.at(0, 0, 0, 0));
        let jumped = matches!(midnight.offset(), AmbiguousOffset::Gap { .. });
        let resolved = midnight.compatible().ok()?;
        if !jumped {
            return Some(resolved.as_millisecond());
        }
        // Resolved, a midnight inside a jump lies as far after the jump as
        // midnight was into it. The day begins at the jump itself.
        let after = resolved.checked_add(jiff::SignedDuration::from_nanos(1)).ok()?;
        zone.0.preceding(after).next().map(|jump| jump.timestamp().as_millisecond())
    }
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
    }

    #[test]
    fn what_the_calendar_does_not_have_is_no_answer() {
        assert_eq!(Day::new(2026, 2, 29), None);
        assert_eq!(Zone::named("Europe/Atlantis"), None);
        assert_eq!(Day::of(i64::MAX, &zone("UTC")), None);
        assert!(Day::of(0, &Zone::reader()).is_some(), "the reader's zone is always one");
    }
}
