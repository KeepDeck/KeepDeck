//! Which stretch of time a period is, what it is compared with, and how long
//! an answer about the two holds.
//!
//! Whoever sums or compares takes the two spans as given and never works one
//! out from the other: another way to choose them is another function here,
//! and nothing else.

use keepdeck_calendar::{Clock, Day, Hour, Zone};
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use ts_rs::TS;

/// A day of the reader's calendar: "2026-12-22".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, TS)]
#[ts(export, export_to = "usage/", rename = "CalendarDate", type = "string")]
pub struct Date(pub Day);

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Date, D::Error> {
        let text = String::deserialize(from)?;
        Day::read(&text).map(Date).ok_or_else(|| de::Error::invalid_value(de::Unexpected::Str(&text), &"a date like 2026-12-22"))
    }
}

/// A period by its name, on the reader's calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "usage/", rename = "UsagePeriod")]
pub enum Period {
    Today,
    /// So many calendar days, today among them.
    Last { days: u16 },
    /// Everything the ledger holds.
    All,
    /// The calendar week, from Monday, that a date lies in: this one for
    /// none, and for one ahead of it.
    Week { of: Option<Date> },
    /// So many calendar weeks, this one among them.
    Weeks { count: u16 },
    /// From one calendar day to another, both of them in it, in whichever
    /// order they are named. A day ahead of today is today.
    Days { first: Date, last: Date },
}

/// From one instant to another, both of them in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: i64,
    pub to: i64,
}

impl Span {
    pub fn holds(&self, at: i64) -> bool {
        self.from <= at && at <= self.to
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spans {
    pub current: Span,
    /// What it is compared with.
    pub prior: Option<Span>,
}

/// The spans of `period` as they are at `now`, in a ledger whose first row
/// happened at `began`. None past the years the calendar covers.
///
/// The prior span is the same number of calendar days just before, up to the
/// same clock time of its last day: what was used by ten to three is set
/// against what was used by ten to three, however long either day is. A week
/// that is over is set against the whole week before it, and picked days that
/// are over against as many whole days.
pub fn spans(period: Period, now: i64, began: Option<i64>, zone: &Zone) -> Option<Spans> {
    let today = Day::of(now, zone)?;
    match period {
        Period::Today => up_to_now(now, today, today, 1, zone),
        Period::Last { days } => {
            let days = i32::from(days.max(1));
            up_to_now(now, today, today.plus(1 - days)?, days, zone)
        }
        Period::All => {
            let from = began.map_or(now, |began| began.min(now));
            Some(Spans { current: Span { from, to: now }, prior: None })
        }
        Period::Week { of } => {
            let Week { monday, over, .. } = week(of, now, zone)?;
            if !over {
                return up_to_now(now, today, monday, WEEK_DAYS, zone);
            }
            whole(monday, WEEK_DAYS, zone)
        }
        Period::Weeks { count } => {
            let first = today.monday()?.plus(WEEK_DAYS * (1 - i32::from(count.max(1))))?;
            Some(Spans { current: Span { from: first.begins(zone)?, to: now }, prior: None })
        }
        Period::Days { first, last } => {
            let (first, last) = picked(first, last, today);
            let days = last.days_since(first) + 1;
            if last == today {
                return up_to_now(now, today, first, days, zone);
            }
            whole(first, days, zone)
        }
    }
}

/// The first and the last day of [`Period::Days`].
fn picked(Date(one): Date, Date(other): Date, today: Day) -> (Day, Day) {
    (one.min(other).min(today), one.max(other).min(today))
}

/// Whether `period` is the day of `now` alone, by whichever name.
pub fn is_today(period: Period, now: i64, zone: &Zone) -> Option<bool> {
    let today = Day::of(now, zone)?;
    Some(match period {
        Period::Today => true,
        Period::Days { first, last } => picked(first, last, today) == (today, today),
        Period::Last { .. } | Period::All | Period::Week { .. } | Period::Weeks { .. } => false,
    })
}

/// So many whole `days` from `first`, and as many just before them.
fn whole(first: Day, days: i32, zone: &Zone) -> Option<Spans> {
    let span = |first: Day| Some(Span { from: first.begins(zone)?, to: first.plus(days)?.begins(zone)? - 1 });
    Some(Spans { current: span(first)?, prior: Some(span(first.plus(-days)?)?) })
}

/// From `first` up to `now`, and the same so many `days` earlier.
fn up_to_now(now: i64, today: Day, first: Day, days: i32, zone: &Zone) -> Option<Spans> {
    let prior = Span { from: first.plus(-days)?.begins(zone)?, to: by_the_same_clock(now, today, -days, zone)? };
    Some(Spans { current: Span { from: first.begins(zone)?, to: now }, prior: Some(prior) })
}

const WEEK_DAYS: i32 = 7;

/// A week of the calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Week {
    pub monday: Day,
    /// It is not the one of `now`.
    pub over: bool,
    /// The Monday of the week after; none when that is the one of `now`, and
    /// none for that one.
    pub after: Option<Day>,
}

impl Week {
    /// The Monday of the week before.
    pub fn before(&self) -> Option<Day> {
        self.monday.plus(-WEEK_DAYS)
    }
}

/// The week `of` lies in, as [`Period::Week`] says.
pub fn week(of: Option<Date>, now: i64, zone: &Zone) -> Option<Week> {
    let this = Day::of(now, zone)?.monday()?;
    let monday = match of {
        Some(Date(day)) => day.monday()?.min(this),
        None => this,
    };
    let after = monday.plus(WEEK_DAYS).filter(|next| *next < this);
    Some(Week { monday, over: monday < this, after })
}

/// The last instant, so many `days` from `today`, that the clock has come to
/// at `now`. While a clock that was set back repeats itself, that is all it
/// had shown by then: a span that ends here never gets shorter.
fn by_the_same_clock(now: i64, today: Day, days: i32, zone: &Zone) -> Option<i64> {
    match Clock::had_come_to(now, zone) {
        None => today.plus(days)?.at(Clock::of(now, zone)?, zone),
        // The moment itself is the first of what it has not shown yet. It
        // may lie on the next day.
        Some((reached, clock)) => {
            let days = if reached > today { days + 1 } else { days };
            Some(today.plus(days)?.at(clock, zone)? - 1)
        }
    }
}

/// Until when an answer given at `now` holds if nothing is booked: always
/// later than `now`, and the first moment at which it may read otherwise.
/// That is the next midnight, or with `hourly` the next hour; a row dated
/// after `now` that comes to pass; or a row that enters or leaves the prior
/// span.
///
/// When the last happens is asked of `spans_at`, the function that made the
/// spans, and not told by the row's own clock time: a row in an hour shown
/// twice has a clock time that is over before the row comes in. Ask for
/// just the first row at or after each boundary. Until the next
/// midnight, neither end of the prior span may go back.
pub fn holds_until(
    now: i64,
    spans_at: impl Fn(i64) -> Option<Spans>,
    hourly: bool,
    next_at_or_after: impl Fn(i64) -> Option<i64>,
    zone: &Zone,
) -> Option<i64> {
    let midnight = Day::of(now, zone)?.plus(1)?.begins(zone)?;
    // A clock set back over midnight shows a day's end after its midnight.
    let turn = if hourly || midnight <= now { Hour::after(now, zone)? } else { midnight };
    let ahead = now.checked_add(1).and_then(&next_at_or_after);
    let until = ahead.map_or(turn, |ahead| ahead.min(turn));
    let Some(prior) = spans_at(now)?.prior else { return Some(until) };
    let enters = prior.to.checked_add(1).and_then(&next_at_or_after);
    let leaves = next_at_or_after(prior.from).filter(|at| prior.holds(*at));
    let differs = |at: i64| {
        let then = spans_at(at)?.prior?;
        Some(enters.is_some_and(|row| row <= then.to) || leaves.is_some_and(|row| row < then.from))
    };
    if !differs(until)? {
        return Some(until);
    }
    let (mut same, mut other) = (now, until);
    while other - same > 1 {
        let between = same + (other - same) / 2;
        match differs(between)? {
            true => other = between,
            false => same = between,
        }
    }
    Some(other)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: i64 = 60_000;
    const HOUR: i64 = 60 * MINUTE;
    const WEEK: Period = Period::Last { days: 7 };

    fn zone(name: &str) -> Zone {
        Zone::named(name).unwrap()
    }

    /// The first instant a clock shows it.
    fn local(zone: &Zone, (month, day): (i8, i8), (hour, minute): (i8, i8)) -> i64 {
        Day::new(2026, month, day).unwrap().at(Clock::new(hour, minute).unwrap(), zone).unwrap()
    }

    fn prior(period: Period, now: i64, zone: &Zone) -> Span {
        spans(period, now, Some(0), zone).unwrap().prior.unwrap()
    }

    fn next(rows: &[i64]) -> impl Fn(i64) -> Option<i64> + '_ {
        move |from| rows.iter().copied().filter(|at| *at >= from).min()
    }

    fn until(period: Period, now: i64, rows: &[i64], zone: &Zone) -> i64 {
        let spans_at = |at| spans(period, at, Some(0), zone);
        holds_until(now, spans_at, is_today(period, now, zone).unwrap(), next(rows), zone).unwrap()
    }

    #[test]
    fn a_period_is_whole_days_up_to_now_and_as_many_days_before_it() {
        let berlin = zone("Europe/Berlin");
        let now = local(&berlin, (12, 22), (14, 50));
        let of = |period, from, before| {
            let current = Span { from: local(&berlin, from, (0, 0)), to: now };
            let (first, last) = before;
            let prior = Span { from: local(&berlin, first, (0, 0)), to: local(&berlin, last, (14, 50)) };
            assert_eq!(spans(period, now, Some(0), &berlin), Some(Spans { current, prior: Some(prior) }), "{period:?}");
        };
        of(Period::Today, (12, 22), ((12, 21), (12, 21)));
        of(WEEK, (12, 16), ((12, 9), (12, 15)));
        of(Period::Last { days: 30 }, (11, 23), ((10, 24), (11, 22)));
        of(Period::Last { days: 90 }, (9, 24), ((6, 26), (9, 23)));
        assert!(prior(Period::Today, now, &berlin).holds(local(&berlin, (12, 21), (14, 50))), "that time included");
    }

    #[test]
    fn all_there_is_begins_with_the_first_row_and_has_nothing_before_it() {
        let utc = zone("UTC");
        let all = |began| spans(Period::All, 1_000, began, &utc).unwrap();
        assert_eq!(all(Some(400)), Spans { current: Span { from: 400, to: 1_000 }, prior: None });
        assert_eq!(all(None).current, Span { from: 1_000, to: 1_000 });
        assert_eq!(all(Some(2_000)).current, Span { from: 1_000, to: 1_000 }, "a row dated ahead begins nothing yet");
    }

    #[test]
    fn it_is_compared_up_to_the_same_clock_time_also_where_the_clock_changes() {
        let berlin = zone("Europe/Berlin");
        let to = |now| prior(Period::Today, now, &berlin).to;
        // Not the same time since midnight, which is an hour off.
        assert_eq!(to(local(&berlin, (10, 25), (12, 0))), local(&berlin, (10, 24), (12, 0)));
        assert_eq!(to(local(&berlin, (3, 29), (12, 0))), local(&berlin, (3, 28), (12, 0)));
        assert_eq!(to(local(&berlin, (10, 26), (12, 0))), local(&berlin, (10, 25), (12, 0)));
        // Shown twice today: the first time as ever, the second time all of
        // what the clock had shown by then.
        let half_past_two = local(&berlin, (10, 25), (2, 30));
        assert_eq!(to(half_past_two), local(&berlin, (10, 24), (2, 30)));
        assert_eq!(to(half_past_two + HOUR), local(&berlin, (10, 24), (3, 0)) - 1);
        // Shown twice yesterday: the first. Not shown yesterday: the moment
        // the clock jumped.
        assert_eq!(to(local(&berlin, (10, 26), (2, 30))), half_past_two);
        let jump = local(&berlin, (3, 29), (3, 0));
        assert_eq!(to(local(&berlin, (3, 30), (2, 30))), jump);
        assert!(!prior(Period::Today, local(&berlin, (3, 30), (2, 30)), &berlin).holds(jump + 10 * MINUTE));
    }

    #[test]
    fn a_clock_set_back_by_two_hours_had_shown_them_both() {
        // 03:00 became 01:00.
        let troll = zone("Antarctica/Troll");
        let three = local(&troll, (10, 24), (3, 0)) - 1;
        for first in [(1, 30), (2, 30)] {
            let second = local(&troll, (10, 25), first) + 2 * HOUR;
            assert_eq!(prior(Period::Today, second, &troll).to, three, "{first:?}");
        }
    }

    #[test]
    fn what_was_before_never_gets_shorter_while_a_day_goes_on() {
        let days = [("Europe/Berlin", (10, 25)), ("Europe/Berlin", (3, 29)), ("Europe/Berlin", (10, 26)), ("Europe/Berlin", (3, 30)), ("Antarctica/Troll", (10, 25)), ("Australia/Lord_Howe", (4, 5)), ("Australia/Lord_Howe", (10, 4))];
        for (name, day) in days {
            let zone = zone(name);
            let begins = local(&zone, day, (0, 0));
            // Of a day alone, what was before is the day before: its clock may
            // have changed too.
            for period in [WEEK, Period::Last { days: 1 }] {
                let ends: Vec<i64> = (0..6 * 60).map(|minute| prior(period, begins + minute * MINUTE, &zone).to).collect();
                assert!(ends.is_sorted(), "{name} {day:?} {period:?}");
            }
        }
    }

    fn day(year: i16, month: i8, day: i8) -> Day {
        Day::new(year, month, day).unwrap()
    }

    fn moment(zone: &Zone, day: Day, (hour, minute): (i8, i8)) -> i64 {
        day.at(Clock::new(hour, minute).unwrap(), zone).unwrap()
    }

    fn week_of(of: Option<Day>, now: i64, zone: &Zone) -> Spans {
        spans(Period::Week { of: of.map(Date) }, now, Some(0), zone).unwrap()
    }

    fn from_to(zone: &Zone, from: Day, to: i64) -> Span {
        Span { from: from.begins(zone).unwrap(), to }
    }

    #[test]
    fn a_week_that_goes_on_is_compared_up_to_the_same_weekday_and_clock_time() {
        let berlin = zone("Europe/Berlin");
        // The clock changes on the first and the third of these Sundays.
        for sunday in [day(2026, 10, 25), day(2026, 11, 1), day(2027, 3, 28), day(2027, 4, 4)] {
            let before = |days: i32| sunday.plus(-days).unwrap();
            let now = moment(&berlin, sunday, (12, 0));
            let current = from_to(&berlin, before(6), now);
            let prior = from_to(&berlin, before(13), moment(&berlin, before(7), (12, 0)));
            assert_eq!(week_of(None, now, &berlin), Spans { current, prior: Some(prior) }, "{sunday}");
        }
        // The Sunday before had no half past two: up to the jump.
        let prior = week_of(None, moment(&berlin, day(2027, 4, 4), (2, 30)), &berlin).prior.unwrap();
        assert_eq!(prior.to, moment(&berlin, day(2027, 3, 28), (3, 0)));
    }

    #[test]
    fn a_week_that_is_over_is_set_against_the_whole_week_before() {
        let berlin = zone("Europe/Berlin");
        let now = moment(&berlin, day(2026, 11, 5), (10, 0));
        let whole = |monday: Day| from_to(&berlin, monday, monday.plus(7).unwrap().begins(&berlin).unwrap() - 1);
        let (current, prior) = (whole(day(2026, 10, 26)), whole(day(2026, 10, 19)));
        assert_eq!(week_of(Some(day(2026, 10, 26)), now, &berlin), Spans { current, prior: Some(prior) });
        assert_eq!((prior.to + 1 - prior.from) / HOUR, 7 * 24 + 1, "the clock was set back in it");
        // That lasts: a row of then neither enters nor leaves it.
        let spans_at = |at| spans(Period::Week { of: Some(Date(day(2026, 10, 26))) }, at, Some(0), &berlin);
        let rows = [moment(&berlin, day(2026, 10, 22), (11, 0))];
        assert_eq!(holds_until(now, spans_at, false, next(&rows), &berlin), day(2026, 11, 6).begins(&berlin));
    }

    #[test]
    fn a_week_begins_with_the_first_instant_of_its_monday_also_across_a_new_year() {
        let berlin = zone("Europe/Berlin");
        let monday = day(2026, 12, 21).begins(&berlin).unwrap();
        let before = day(2026, 12, 14).begins(&berlin).unwrap();
        let spans = week_of(None, monday, &berlin);
        assert_eq!(spans, Spans { current: Span { from: monday, to: monday }, prior: Some(Span { from: before, to: before }) });
        assert_eq!(week_of(None, monday - 1, &berlin).current, Span { from: before, to: monday - 1 });

        let now = moment(&berlin, day(2027, 1, 2), (9, 0));
        assert_eq!(week_of(None, now, &berlin).current, from_to(&berlin, day(2026, 12, 28), now));
    }

    #[test]
    fn a_week_is_named_by_any_of_its_days_and_one_ahead_is_this_one() {
        let utc = zone("UTC");
        let now = moment(&utc, day(2026, 12, 22), (9, 0));
        let of = |named| week(Some(Date(named)), now, &utc).unwrap();
        let this = Week { monday: day(2026, 12, 21), over: false, after: None };
        let last = Week { monday: day(2026, 12, 14), over: true, after: None };
        assert_eq!(week(None, now, &utc), Some(this));
        assert_eq!([day(2026, 12, 14), day(2026, 12, 17), day(2026, 12, 20)].map(of), [last; 3]);
        assert_eq!([day(2026, 12, 21), day(2026, 12, 27), day(2026, 12, 28), day(2028, 1, 1)].map(of), [this; 4]);
        assert_eq!([day(2026, 12, 13), day(2025, 12, 31)].map(|named| of(named).after), [Some(day(2026, 12, 14)), Some(day(2026, 1, 5))]);
    }

    #[test]
    fn what_a_week_is_compared_with_grows_as_the_week_goes_on() {
        let berlin = zone("Europe/Berlin");
        let now = moment(&berlin, day(2026, 12, 23), (14, 0));
        let row = moment(&berlin, day(2026, 12, 16), (15, 0));
        assert_eq!(until(Period::Week { of: None }, now, &[row], &berlin), moment(&berlin, day(2026, 12, 23), (15, 0)));
    }

    #[test]
    fn so_many_weeks_are_whole_ones_up_to_now_and_have_nothing_before_them() {
        let berlin = zone("Europe/Berlin");
        let now = moment(&berlin, day(2026, 12, 22), (9, 0));
        let of = |count| spans(Period::Weeks { count }, now, Some(0), &berlin).unwrap();
        assert_eq!(of(18), Spans { current: from_to(&berlin, day(2026, 8, 24), now), prior: None });
        assert_eq!(of(1).current, from_to(&berlin, day(2026, 12, 21), now));
        assert_eq!(of(0), of(1));
    }

    fn days(first: Day, last: Day) -> Period {
        Period::Days { first: Date(first), last: Date(last) }
    }

    fn picked_days(first: Day, last: Day, now: i64, zone: &Zone) -> Spans {
        spans(days(first, last), now, Some(0), zone).unwrap()
    }

    /// Every instant of so many days.
    fn whole_days(zone: &Zone, first: Day, count: i32) -> Span {
        from_to(zone, first, first.plus(count).unwrap().begins(zone).unwrap() - 1)
    }

    #[test]
    fn picked_days_that_are_over_are_whole_and_set_against_as_many_whole_days_before() {
        let berlin = zone("Europe/Berlin");
        let now = moment(&berlin, day(2026, 12, 23), (14, 50));
        let of = |first, last, count, before| {
            let expected = Spans { current: whole_days(&berlin, first, count), prior: Some(whole_days(&berlin, before, count)) };
            assert_eq!(picked_days(first, last, now, &berlin), expected);
            assert_eq!(picked_days(last, first, now, &berlin), expected, "named the other way round");
        };
        of(day(2026, 12, 16), day(2026, 12, 16), 1, day(2026, 12, 15));
        of(day(2026, 12, 22), day(2026, 12, 22), 1, day(2026, 12, 21));
        of(day(2026, 12, 8), day(2026, 12, 14), 7, day(2026, 12, 1));
        of(day(2024, 2, 28), day(2024, 3, 2), 4, day(2024, 2, 24));
        of(day(2025, 12, 28), day(2026, 1, 3), 7, day(2025, 12, 21));
    }

    #[test]
    fn a_picked_day_and_the_one_before_it_are_as_long_as_they_were() {
        let berlin = zone("Europe/Berlin");
        let now = moment(&berlin, day(2027, 6, 1), (9, 0));
        let hours = |span: Span| (span.to + 1 - span.from) / HOUR;
        let long = |picked| {
            let Spans { current, prior } = picked_days(picked, picked, now, &berlin);
            (hours(current), hours(prior.unwrap()))
        };
        assert_eq!((long(day(2026, 10, 25)), long(day(2026, 10, 26))), ((25, 24), (24, 25)));
        assert_eq!((long(day(2027, 3, 28)), long(day(2027, 3, 29))), ((23, 24), (24, 23)));
    }

    #[test]
    fn picked_days_with_today_as_the_last_are_the_same_as_so_many_up_to_now() {
        let berlin = zone("Europe/Berlin");
        // The second and the third are in the hour shown twice.
        let two = moment(&berlin, day(2026, 10, 25), (2, 30));
        for now in [moment(&berlin, day(2026, 12, 23), (14, 50)), two, two + HOUR] {
            let today = Day::of(now, &berlin).unwrap();
            let same = |first: Day, period| assert_eq!(Some(picked_days(first, today, now, &berlin)), spans(period, now, Some(0), &berlin));
            same(today, Period::Today);
            same(today.plus(-6).unwrap(), WEEK);
        }
    }

    #[test]
    fn a_picked_day_ahead_of_today_is_today() {
        let berlin = zone("Europe/Berlin");
        let now = moment(&berlin, day(2026, 12, 23), (14, 50));
        let (today, ahead, later) = (day(2026, 12, 23), day(2026, 12, 24), day(2027, 2, 1));
        let first = day(2026, 12, 20);
        assert_eq!(picked_days(first, ahead, now, &berlin), picked_days(first, today, now, &berlin));
        assert_eq!(picked_days(ahead, first, now, &berlin), picked_days(first, today, now, &berlin));
        for (first, last) in [(today, ahead), (ahead, later), (later, ahead)] {
            assert_eq!(picked_days(first, last, now, &berlin), picked_days(today, today, now, &berlin));
            assert_eq!(is_today(days(first, last), now, &berlin), Some(true));
        }
        assert_eq!(is_today(days(first, today), now, &berlin), Some(false));
        assert_eq!(is_today(days(first, first), now, &berlin), Some(false));
    }

    #[test]
    fn picked_days_stay_where_they_are_at_midnight_and_the_last_becomes_a_whole_one() {
        let berlin = zone("Europe/Berlin");
        let (first, last) = (day(2026, 12, 22), day(2026, 12, 23));
        let midnight = day(2026, 12, 24).begins(&berlin).unwrap();
        let before = picked_days(first, last, midnight - 1, &berlin);
        let whole = Spans { current: whole_days(&berlin, first, 2), prior: Some(whole_days(&berlin, day(2026, 12, 20), 2)) };
        assert_eq!(before.current, whole.current, "all of it has gone by");
        assert_eq!(picked_days(first, last, midnight, &berlin), whole);
        assert_eq!(picked_days(first, last, midnight + 40 * 24 * HOUR, &berlin), whole, "for good");
    }

    #[test]
    fn an_answer_about_picked_days_holds_as_long_as_one_about_the_same_days_by_another_name() {
        let berlin = zone("Europe/Berlin");
        let now = moment(&berlin, day(2026, 12, 23), (14, 50));
        let (today, midnight) = (day(2026, 12, 23), moment(&berlin, day(2026, 12, 24), (0, 0)));
        assert_eq!(until(days(today, today), now, &[], &berlin), moment(&berlin, today, (15, 0)));
        assert_eq!(until(days(day(2026, 12, 17), today), now, &[], &berlin), midnight);
        // What the days before used at three comes in at three.
        let row = moment(&berlin, day(2026, 12, 16), (15, 0));
        assert_eq!(until(days(day(2026, 12, 17), today), now, &[row], &berlin), moment(&berlin, today, (15, 0)));
        // Of days that are over, nothing comes in or leaves.
        assert_eq!(until(days(day(2026, 12, 17), day(2026, 12, 22)), now, &[row], &berlin), midnight);
    }

    /// At midnight of the 30th the clock goes back to 23:00 of the 29th.
    #[test]
    fn a_day_whose_last_hour_comes_twice_is_set_against_a_whole_one() {
        let cairo = zone("Africa/Cairo");
        let again = local(&cairo, (10, 29), (23, 30)) + HOUR;
        assert_eq!((Day::of(again, &cairo), Clock::of(again, &cairo)), (Day::new(2026, 10, 29), Clock::new(23, 30)), "it is that day still");
        let whole = Span { from: local(&cairo, (10, 28), (0, 0)), to: local(&cairo, (10, 29), (0, 0)) - 1 };
        assert_eq!(prior(Period::Today, again, &cairo), whole);
    }

    #[test]
    fn an_answer_holds_until_the_day_is_over_or_for_today_the_hour() {
        let berlin = zone("Europe/Berlin");
        let now = local(&berlin, (12, 22), (14, 50));
        let midnight = local(&berlin, (12, 23), (0, 0));
        assert_eq!(until(WEEK, now, &[], &berlin), midnight);
        assert_eq!(until(Period::All, now, &[now - HOUR], &berlin), midnight);
        assert_eq!(until(Period::Today, now, &[], &berlin), local(&berlin, (12, 22), (15, 0)));
        assert_eq!(until(WEEK, midnight, &[], &berlin), local(&berlin, (12, 24), (0, 0)), "later than now, at midnight too");
        assert_eq!(until(Period::Today, midnight, &[], &berlin), midnight + HOUR);
        // The hour shown twice ends twice.
        let two = local(&berlin, (10, 25), (2, 0));
        assert_eq!(until(Period::Today, two, &[], &berlin), two + HOUR);
        assert_eq!(until(Period::Today, two + HOUR, &[], &berlin), two + 2 * HOUR);
    }

    #[test]
    fn it_ends_when_a_row_dated_ahead_comes_to_pass() {
        let utc = zone("UTC");
        let now = local(&utc, (12, 22), (14, 50));
        for period in [Period::Today, WEEK, Period::All] {
            assert_eq!(until(period, now, &[now, now + 5 * MINUTE, now + 2 * MINUTE], &utc), now + 2 * MINUTE);
        }
    }

    #[test]
    fn it_ends_when_a_row_comes_into_what_it_is_compared_with() {
        let berlin = zone("Europe/Berlin");
        // Yesterday at 15:00, nothing booked today.
        let now = local(&berlin, (12, 22), (14, 50));
        let row = local(&berlin, (12, 15), (15, 0));
        assert_eq!(until(WEEK, now, &[row], &berlin), local(&berlin, (12, 22), (15, 0)));
        assert_eq!(until(WEEK, now, &[row - 20 * MINUTE], &berlin), local(&berlin, (12, 23), (0, 0)), "it is in already");

        // Yesterday's second 02:30 is over when the clock shows 02:30 today,
        // and comes in once it has passed the whole hour.
        let day = Period::Last { days: 1 };
        let second = local(&berlin, (10, 25), (2, 30)) + HOUR;
        let three = local(&berlin, (10, 26), (3, 0));
        for minutes in [30, 31, 59] {
            assert_eq!(until(day, three - HOUR + minutes * MINUTE, &[second], &berlin), three);
        }
        assert_eq!(until(day, three, &[second], &berlin), local(&berlin, (10, 27), (0, 0)), "asked again once");

        // Today's clock jumps over 02:30.
        let jump = local(&berlin, (3, 29), (3, 0));
        assert_eq!(until(day, jump - MINUTE, &[local(&berlin, (3, 28), (2, 30))], &berlin), jump);
        // Yesterday's jumped to 03:00, so ten past is ten past.
        let row = jump + 10 * MINUTE;
        assert_eq!(until(day, local(&berlin, (3, 30), (2, 30)), &[row], &berlin), local(&berlin, (3, 30), (3, 10)));
    }

    /// Asked at any moment of a day the clock changes on, or of the day
    /// after: what it says is later, nothing changes before it, and unless a
    /// midnight is why, something does then.
    #[test]
    fn it_is_neither_too_early_nor_too_late_wherever_the_clock_changes() {
        let days = [("Europe/Berlin", (10, 25)), ("Europe/Berlin", (3, 29)), ("Antarctica/Troll", (10, 25)), ("Australia/Lord_Howe", (4, 5)), ("Australia/Lord_Howe", (10, 4))];
        for (name, day) in days {
            let zone = zone(name);
            let begins = local(&zone, day, (0, 0));
            let rows: Vec<i64> = (-9 * 24 * 6..0).map(|step| begins + step * 10 * MINUTE + 3 * MINUTE).collect();
            // The app's own, and one a week back as another tab may want it.
            let week_before = |at: i64| {
                let spans = spans(Period::Today, at, Some(0), &zone)?;
                let today = Day::of(at, &zone)?;
                let prior = Span { from: today.plus(-7)?.begins(&zone)?, to: by_the_same_clock(at, today, -7, &zone)? };
                Some(Spans { prior: Some(prior), ..spans })
            };
            let own = |at: i64| spans(Period::Last { days: 1 }, at, Some(0), &zone);
            let both: [&dyn Fn(i64) -> Option<Spans>; 2] = [&own, &week_before];
            for spans_at in both {
                let held = |at: i64| {
                    let prior = spans_at(at).unwrap().prior.unwrap();
                    rows.iter().copied().filter(|row| prior.holds(*row)).collect::<Vec<_>>()
                };
                for minute in (0..30 * 60).step_by(7) {
                    let now = begins + minute * MINUTE;
                    let until = holds_until(now, spans_at, false, next(&rows), &zone).unwrap();
                    assert!(until > now);
                    assert_eq!(held(until - 1), held(now), "{name} {day:?}, minute {minute}");
                    let midnight = Clock::of(until, &zone) == Clock::new(0, 0);
                    assert!(midnight || held(until) != held(now), "{name} {day:?}, minute {minute}");
                }
            }
        }
    }
}
