//! Will the window last until its reset? A pace taken from the last readings
//! of its present run, the recent ones weighing more, and drawn on from
//! there.

#[cfg(test)]
mod tests;

use super::series::{present_run, Read, HEARTBEAT_MS};
use super::window::Period;

const MINUTE_MS: f64 = 60_000.0;
const HOUR_MS: f64 = 60.0 * MINUTE_MS;

/// Past this a reading is no longer evidence of the present.
pub const STALE_MS: i64 = 30 * 60_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Forecast {
    /// Too little to go by: few readings, a short span, old ones, or a
    /// window that is over.
    Unknown,
    /// Enough readings, and they contradict each other: use fell in a run
    /// it can only rise in.
    Contradictory,
    /// Nothing is being spent.
    Idle,
    /// The pace does not reach the limit before the reset.
    Lasts {
        /// Where it would, at the reset or after.
        out_at: i64,
        /// Where it leaves the window at the reset, 0 to 100.
        end_pct: f64,
    },
    /// The pace reaches the limit before the reset.
    Out { out_at: i64, urgency: Urgency },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    /// So near the reset that it may as well not.
    TooClose,
    Warn,
    /// Within the hour, by readings still coming in. The only one an alarm
    /// may sound for.
    Critical,
}

/// How far back from the newest reading the pace is taken: 45 minutes say
/// much of five hours and nothing of a week.
fn lookback_ms(lasts_ms: Option<i64>) -> f64 {
    lasts_ms.map_or(6.0 * HOUR_MS, |lasts| (lasts as f64 * 0.05).clamp(45.0 * MINUTE_MS, 24.0 * HOUR_MS))
}

/// How long a stretch of readings must be to be drawn on: a week told from
/// five busy minutes ran out in an hour.
fn evidence_ms(lasts_ms: Option<i64>) -> f64 {
    lasts_ms.map_or(15.0 * MINUTE_MS, |lasts| (lasts as f64 * 0.01).max(5.0 * MINUTE_MS))
}

/// How near the reset is too near to call, or the answer would flicker.
fn margin_ms(lasts_ms: Option<i64>) -> f64 {
    lasts_ms.map_or(2.0 * MINUTE_MS, |lasts| (lasts as f64 * 0.02).max(2.0 * MINUTE_MS))
}

/// Points per millisecond: the line fitted through all of `tail`, a
/// reading's weight halving with every third of the span it lies back.
///
/// All of them, since whole percents carry a point of noise each and the two
/// ends alone would put it all on the slope; weighted, since a plain fit
/// cannot tell work just begun from work just ended. Both axes are counted
/// from the newest reading, so a flat tail gives exactly nothing.
fn pace(tail: &[Read], first: &Read, newest: &Read) -> f64 {
    let half_life = (newest.at - first.at) as f64 / 3.0;
    let points = || {
        tail.iter().map(|read| {
            let at = (read.at - newest.at) as f64;
            (if half_life > 0.0 { (at / half_life).exp2() } else { 1.0 }, at, read.used_pct - newest.used_pct)
        })
    };
    let (weight, at, pct) = points().fold((0.0, 0.0, 0.0), |(sum, ats, pcts), (w, at, pct)| (sum + w, ats + w * at, pcts + w * pct));
    let (mean_at, mean_pct) = (at / weight, pct / weight);
    let (covariance, variance) = points().fold((0.0, 0.0), |(covariance, variance), (w, at, pct)| {
        let off = at - mean_at;
        (covariance + w * off * (pct - mean_pct), variance + w * off * off)
    });
    if variance == 0.0 { 0.0 } else { covariance / variance }
}

pub fn forecast(reads: &[Read], period: &Period, now: i64) -> Forecast {
    if period.over(now) {
        return Forecast::Unknown;
    }
    let lasts = period.lasts_ms();
    let run: Vec<Read> = present_run(reads, period).into_iter().filter(|read| read.at <= now).collect();
    let Some(newest) = run.last() else { return Forecast::Unknown };
    // Counted from the newest reading, not from the clock: only a reading
    // may change what the pace is taken from.
    let tail: Vec<Read> = run.iter().filter(|read| read.at as f64 >= newest.at as f64 - lookback_ms(lasts)).copied().collect();
    let [first, .., _] = tail.as_slice() else { return Forecast::Unknown };
    if now - newest.at > STALE_MS || ((newest.at - first.at) as f64) < evidence_ms(lasts) {
        return Forecast::Unknown;
    }
    let pace = pace(&tail, first, newest);
    if pace < 0.0 {
        return Forecast::Contradictory;
    }
    if pace == 0.0 {
        return Forecast::Idle;
    }
    let out = newest.at as f64 + (100.0 - newest.used_pct) / pace;
    // Readings have stopped coming: what they said stands, but silence alone
    // must not make it worse.
    let silent = now - newest.at > HEARTBEAT_MS + 60_000;
    if out <= now as f64 {
        return if silent { Forecast::Unknown } else { Forecast::Out { out_at: now, urgency: Urgency::Critical } };
    }
    let out_at = out.round() as i64;
    let urgency = if !silent && out - (now as f64) < HOUR_MS { Urgency::Critical } else { Urgency::Warn };
    match period.resets_at.map(|reset| reset as f64) {
        Some(reset) if out >= reset => {
            Forecast::Lasts { out_at, end_pct: (newest.used_pct + pace * (reset - newest.at as f64)).min(100.0) }
        }
        Some(reset) if out >= reset - margin_ms(lasts) => Forecast::Out { out_at, urgency: Urgency::TooClose },
        _ => Forecast::Out { out_at, urgency },
    }
}
