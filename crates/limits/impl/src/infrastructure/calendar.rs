//! The calendar behind the domain's [`Calendar`]: the days of one zone, or
//! of whichever this computer is set to when it is asked.

use keepdeck_calendar::Zone;

use crate::domain::port::Calendar;
use crate::domain::reading::Day;

/// The reader's own calendar.
pub struct ReadersCalendar;

impl Calendar for ReadersCalendar {
    fn day_of(&self, at: i64) -> Option<Day> {
        Zone::reader().day_of(at)
    }
}

impl Calendar for Zone {
    fn day_of(&self, at: i64) -> Option<Day> {
        day(keepdeck_calendar::Day::of(at, self)?)
    }
}

pub fn day(date: keepdeck_calendar::Day) -> Option<Day> {
    Some(Day { year: date.year(), month: date.month().try_into().ok()?, day: date.day().try_into().ok()? })
}
