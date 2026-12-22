//! How a window was used up in its present run, and where its pace takes it:
//! the values alone. How they are drawn is the page's.

use super::forecast::Forecast;
use super::series::{present_run, Read};
use super::window::Period;

/// A run can hold thousands of readings; more than this no drawing can tell
/// apart.
const POINTS: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: i64,
    pub used_pct: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Burn {
    /// The readings of the present run, evenly thinned out, its first and
    /// last among them. One alone is told of as well.
    pub observed: Vec<Point>,
    /// Where the pace ends: at the limit, or at the reset before it. None
    /// without a pace, or with one that ended in the past.
    pub end: Option<Point>,
}

/// `reads` are the window's, in order of time.
pub fn burn(reads: &[Read], period: &Period, forecast: &Forecast, now: i64) -> Burn {
    let mut run = present_run(reads, period);
    run.retain(|read| read.at <= now);
    let end = run.last().and_then(|newest| end(newest, period, forecast, now));
    let observed = thinned(&run).map(|read| Point { at: read.at, used_pct: read.used_pct }).collect();
    Burn { observed, end }
}

fn end(newest: &Read, period: &Period, forecast: &Forecast, now: i64) -> Option<Point> {
    let (Forecast::Out { out_at, .. } | Forecast::Lasts { out_at, .. }) = *forecast else { return None };
    if out_at < now {
        return None;
    }
    let at = period.resets_at.map_or(out_at, |reset| reset.min(out_at));
    let span = out_at - newest.at;
    let left = 100.0 - newest.used_pct;
    let used_pct = match span > 0 {
        true => newest.used_pct + left * ((at - newest.at) as f64 / span as f64),
        false => 100.0,
    };
    Some(Point { at, used_pct })
}

fn thinned(run: &[Read]) -> impl Iterator<Item = &Read> {
    let count = run.len().min(POINTS);
    let stride = if run.len() <= POINTS { 1.0 } else { (run.len() - 1) as f64 / (POINTS - 1) as f64 };
    (0..count).map(move |index| &run[(index as f64 * stride).round() as usize])
}

#[cfg(test)]
mod tests {
    use super::super::forecast::Urgency;
    use super::*;

    const MINUTE: i64 = 60_000;
    const NOW: i64 = 1_797_940_800_000;
    const RESET: i64 = NOW + 60 * MINUTE;
    const PERIOD: Period = Period { length_ms: Some(300 * MINUTE), starts_at: None, resets_at: Some(RESET) };

    /// A reading made so many minutes ago.
    fn read(ago: i64, used_pct: f64) -> Read {
        Read { used_pct, at: NOW - ago * MINUTE, flight_ms: Some(0), resets_at: Some(RESET) }
    }

    fn end_of(reads: &[Read], forecast: Forecast) -> Option<Point> {
        burn(reads, &PERIOD, &forecast, NOW).end
    }

    #[test]
    fn only_the_present_run_is_told_of_and_one_reading_alone_too() {
        let observed = |reads: &[Read]| -> Vec<f64> {
            burn(reads, &PERIOD, &Forecast::Unknown, NOW).observed.iter().map(|point| point.used_pct).collect()
        };
        let of_the_run_before = Read { resets_at: Some(NOW - 40 * MINUTE), ..read(60, 90.0) };
        assert_eq!(observed(&[of_the_run_before, read(30, 5.0), read(10, 8.0)]), [5.0, 8.0], "it was refilled");
        assert_eq!(observed(&[read(10, 8.0)]), [8.0]);
        assert_eq!(observed(&[read(10, 8.0), read(-1, 9.0)]), [8.0], "none from after now");
        assert_eq!(observed(&[]), [0.0; 0]);
    }

    #[test]
    fn a_long_run_is_thinned_out_and_keeps_its_ends() {
        let run: Vec<Read> = (0..1_000)
            .map(|index| Read { at: NOW - (1_000 - index) * 10_000, ..read(0, 1.0 + index as f64 / 20.0) })
            .collect();
        let points = burn(&run, &PERIOD, &Forecast::Unknown, NOW).observed;
        assert_eq!(points.len(), POINTS);
        assert_eq!((points[0].at, points[POINTS - 1].at), (run[0].at, run[999].at));
        assert!(points.windows(2).all(|pair| pair[0].at < pair[1].at), "none twice");
    }

    #[test]
    fn the_pace_ends_at_the_limit_or_at_the_reset_before_it() {
        let run = [read(20, 40.0), read(10, 50.0)];
        let out = |minutes| Forecast::Out { out_at: NOW + minutes * MINUTE, urgency: Urgency::Critical };
        assert_eq!(end_of(&run, out(40)), Some(Point { at: NOW + 40 * MINUTE, used_pct: 100.0 }));
        let lasts = Forecast::Lasts { out_at: NOW + 130 * MINUTE, end_pct: 75.0 };
        assert_eq!(end_of(&run, lasts), Some(Point { at: RESET, used_pct: 75.0 }), "half way to the limit");
    }

    #[test]
    fn a_window_at_its_limit_now_ends_there_and_a_pace_that_is_past_does_not() {
        let out = |at| Forecast::Out { out_at: at, urgency: Urgency::Critical };
        assert_eq!(end_of(&[read(0, 100.0)], out(NOW)), Some(Point { at: NOW, used_pct: 100.0 }));
        assert_eq!(end_of(&[read(10, 50.0)], out(NOW - 1)), None);
        for forecast in [Forecast::Unknown, Forecast::Idle, Forecast::Contradictory] {
            assert_eq!(end_of(&[read(10, 50.0)], forecast), None);
        }
    }
}
