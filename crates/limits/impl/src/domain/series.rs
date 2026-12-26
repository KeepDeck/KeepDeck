//! A window's readings over time: which are worth keeping, for how long, and
//! where one run of the window ends and the next begins.

#[cfg(test)]
mod tests;

use super::window::Period;

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// One reading of a window. Instants are milliseconds since the epoch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Read {
    /// 0 to 100.
    pub used_pct: f64,
    /// The earliest its provider can have looked.
    pub at: i64,
    /// How long after that it still can have: a poll's wait for its answer.
    /// None for a reading whose timing was never kept.
    pub flight_ms: Option<i64>,
    pub resets_at: Option<i64>,
}

/// The slow beat an unchanged window is still written at, so that "nothing
/// is being spent" stays a fresh fact.
pub const HEARTBEAT_MS: i64 = 5 * MINUTE_MS;

/// The smallest use taken for real; anything under it is what a division of
/// counts leaves over.
const SIGNIFICANT_PCT: f64 = 0.1;

/// Whether `next` tells anything `last` did not: use or reset moved, or the
/// beat is due. One no newer than the last never does.
pub fn worth_keeping(last: Option<&Read>, next: &Read) -> bool {
    let Some(last) = last else { return true };
    next.at > last.at
        && ((next.used_pct - last.used_pct).abs() >= SIGNIFICANT_PCT
            || next.resets_at != last.resets_at
            || next.at - last.at >= HEARTBEAT_MS)
}

/// A reset moved forward by no more than this is the same one, told less
/// exactly.
pub const SAME_RESET_MS: i64 = MINUTE_MS;

/// How long after its stamp a reading can have been taken whose timing was
/// never kept: every request is bounded well inside it.
const UNKNOWN_FLIGHT_MS: i64 = MINUTE_MS;

/// How deep a fall must be, in points, to count as a refill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Refill(pub f64);

/// For cutting a series: the reporters send whole percents, so a point of
/// wobble is rounding.
pub const SERIES_REFILL: Refill = Refill(1.0);

/// What a new reading is compared with: where the window stood before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stood {
    pub used_pct: f64,
    pub resets_at: Option<i64>,
}

impl From<&Read> for Stood {
    fn from(read: &Read) -> Stood {
        Stood { used_pct: read.used_pct, resets_at: read.resets_at }
    }
}

/// Whether the window turned over between two readings: the ONE rule, for the
/// series and the alarm alike.
///
/// A run of a window is its reset instant. Where both readings name one, a
/// fall in use under the same reset is noise: one low figure between two
/// honest ones would otherwise start a new run, and the climb back read as
/// spending. That a provider gave the window back and kept its reset takes
/// the readings after it to tell ([`refilled_in_place`]). The reset must have moved forward, and that alone is a
/// correction, or a window that waits for its first use: its end walks with
/// the clock. It turned over where the old reset is past too, or where use
/// fell with the move: a provider can refill a window days before its reset.
/// Whether the old reset is past cannot be told by the clock within a
/// reading's flight, so there an empty window is taken for a new one.
///
/// Where either names no reset, a fall is all there is to go by.
pub fn turned_over(before: Stood, next: &Read, refill: Refill) -> bool {
    let refilled = next.used_pct < before.used_pct - refill.0;
    let (Some(old), Some(new)) = (before.resets_at, next.resets_at) else {
        return refilled;
    };
    if new <= old + SAME_RESET_MS {
        return false;
    }
    if refilled || old <= next.at {
        return true;
    }
    old <= next.at + next.flight_ms.unwrap_or(UNKNOWN_FLIGHT_MS) && next.used_pct < SIGNIFICANT_PCT
}

/// Whether the window was refilled at `next` and kept its reset: a provider
/// can give a week back and leave its end where it was.
///
/// One fall alone does not tell that from a false figure, so [`turned_over`]
/// takes it for none; here what was read after it is known too. A false
/// figure is followed by a step back to where use stood, a refilled window
/// climbs from where it fell to. The newest reading has nothing after it and
/// is taken at its word: a run of one gives no pace, and the next reading
/// settles it.
fn refilled_in_place(reads: &[Read], next: usize) -> bool {
    let (before, fell) = (&reads[next - 1], &reads[next]);
    let Refill(wobble) = SERIES_REFILL;
    let stood = before.used_pct - wobble;
    before.resets_at.is_some()
        && fell.resets_at.is_some()
        && fell.used_pct < stood
        && !reads[next..].windows(2).any(|pair| pair[0].used_pct <= fell.used_pct + wobble && pair[1].used_pct >= stood)
}

/// The readings of the window's present run, from its first use on: the only
/// ones a pace may be taken from. `reads` are in order of time.
///
/// A window owns nothing read before it began: a refill nobody read in time
/// shows no fall. One not used yet keeps its whole run, unless it states its
/// start: that it is idle is what it says, and its end walks with the clock.
pub fn present_run(reads: &[Read], period: &Period) -> Vec<Read> {
    let used = reads.last().is_some_and(|newest| newest.used_pct >= SIGNIFICANT_PCT);
    let began = period.starts_at.or_else(|| period.bounds().filter(|_| used).map(|bounds| bounds.from));
    let own: Vec<Read> = reads
        .iter()
        .filter(|read| began.is_none_or(|from| read.at >= from))
        .copied()
        .collect();
    let start = (1..own.len())
        .rev()
        .find(|&next| {
            turned_over(Stood::from(&own[next - 1]), &own[next], SERIES_REFILL) || refilled_in_place(&own, next)
        })
        .unwrap_or(0);
    let run = &own[start..];
    let used = run.iter().position(|read| read.used_pct >= SIGNIFICANT_PCT).unwrap_or(0);
    run[used..].to_vec()
}

/// How long a window's readings are kept: one and a half of its lengths, so
/// a whole run and room for the one before.
fn kept_ms(length_ms: Option<i64>) -> i64 {
    match length_ms {
        None => 7 * DAY_MS,
        Some(length) => (length + length / 2).clamp(6 * HOUR_MS, 45 * DAY_MS),
    }
}

/// How many of them: a beat for all the time they are kept, and room for the
/// changes between. It never touches a steady window, only a reporter that
/// chatters.
fn kept_at_most(length_ms: Option<i64>) -> usize {
    const BETWEEN_BEATS: i64 = 4_000;
    let beats = (kept_ms(length_ms) + HEARTBEAT_MS - 1) / HEARTBEAT_MS;
    usize::try_from(beats + BETWEEN_BEATS).unwrap_or(usize::MAX)
}

/// Whether a reading is still kept at `now`. One stamped ahead of the clock
/// is not: every later one would look older than it.
pub fn alive(read: &Read, length_ms: Option<i64>, now: i64) -> bool {
    now - read.at <= kept_ms(length_ms) && read.at - now <= MINUTE_MS
}

/// Drop the readings no longer kept at `now`; `read` is an entry's reading.
pub fn prune<T>(entries: &mut Vec<T>, read: impl Fn(&T) -> &Read, length_ms: Option<i64>, now: i64) {
    entries.retain(|entry| alive(read(entry), length_ms, now));
    let over = entries.len().saturating_sub(kept_at_most(length_ms));
    entries.drain(..over);
}
