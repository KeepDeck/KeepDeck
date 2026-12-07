//! The scroll's arithmetic: how fast a gesture moved, whether its view glides
//! on once it ends and how far the glide has gone at any moment, and how far
//! a wheel turn moves.
//!
//! The inertia is ClaudeWrapper's, its constants as they are: the speed is
//! the last movement's, one sample, its time step floored; a glide starts
//! only from [`MOMENTUM_THRESHOLD`], at most at [`MOMENTUM_MAX_VELOCITY`],
//! decays by [`MOMENTUM_DECAY`] every [`MOMENTUM_DECAY_INTERVAL`] and stops
//! below [`MOMENTUM_MIN_VELOCITY`]. Its tick becomes a closed form: a glide
//! is a [`Segment`] — where it starts, its speed and its time — and
//! [`offset_at`] says where it is at any time, so whoever draws reads it on
//! every display frame and nothing ticks.
//!
//! Distances are in points (the page's CSS px), signed as the caller gives
//! them. Time is the caller's: the domain keeps no clock.

#[cfg(test)]
mod tests;

use std::time::Duration;

use keepdeck_vt::Mods;

/// How many points one line of a wheel without precise deltas moves.
pub const NUM_PIXELS_PER_LINE: f64 = 40.0;

/// The decay's reference interval, and the time step of a movement's first
/// sample.
pub const MOMENTUM_DECAY_INTERVAL: Duration = Duration::from_millis(8);

/// The shortest time step a speed is measured over: events delivered
/// together would otherwise give a speed past any real one.
pub const MIN_VELOCITY_TIME_DELTA: Duration = Duration::from_millis(4);

/// What a glide's speed is multiplied by every [`MOMENTUM_DECAY_INTERVAL`].
pub const MOMENTUM_DECAY: f64 = 0.968;

/// The slowest speed, in points a second, a gesture may end with and still
/// glide on.
pub const MOMENTUM_THRESHOLD: f64 = 50.0;

/// The speed, in points a second, below which a glide stops.
pub const MOMENTUM_MIN_VELOCITY: f64 = 1.0;

/// The fastest a glide starts, in points a second.
pub const MOMENTUM_MAX_VELOCITY: f64 = 2000.0;

/// How long a gesture with no phases — a wheel — is silent before it has
/// ended.
pub const GESTURE_END_TIMEOUT: Duration = Duration::from_millis(50);

/// How near the bottom, in points, a view stands and still counts as at
/// the bottom, following the output: a place built from scroll deltas and
/// glides rarely lands on it exactly (ClaudeWrapper's
/// `SCROLL_BOTTOM_EPSILON`).
pub const SCROLL_BOTTOM_EPSILON: f64 = 0.5;

/// How many times farther a turn goes with Option held (xterm's
/// `fastScrollSensitivity` under its `fastScrollModifier`, `alt`).
pub const FAST_SCROLL_SENSITIVITY: f64 = 5.0;

/// A movement's speed, in points a second, and when it was measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub velocity: f64,
    pub at: Duration,
}

/// A glide: from offset `o0` at time `t0`, at speed `v0` points a second,
/// decaying until it stops.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub o0: f64,
    pub v0: f64,
    pub t0: Duration,
}

impl Segment {
    /// When the glide stops: [`stops_after`] its start. Its speed in points
    /// says it — a segment scaled to another unit stops when the one in
    /// points does.
    pub fn stops_at(&self) -> Duration {
        self.t0.saturating_add(stops_after(self.v0))
    }
}

/// The speed of a movement of `delta` at `at`, over the time since `prev`
/// was measured — [`MOMENTUM_DECAY_INTERVAL`] for the first — and never
/// over less than [`MIN_VELOCITY_TIME_DELTA`].
pub fn record(prev: Option<Sample>, delta: f64, at: Duration) -> Sample {
    let step = prev
        .map_or(MOMENTUM_DECAY_INTERVAL, |prev| at.saturating_sub(prev.at))
        .max(MIN_VELOCITY_TIME_DELTA);
    Sample {
        velocity: delta / step.as_secs_f64(),
        at,
    }
}

/// `velocity` no faster than [`MOMENTUM_MAX_VELOCITY`], its sign kept.
pub fn clamped_for_momentum(velocity: f64) -> f64 {
    velocity.clamp(-MOMENTUM_MAX_VELOCITY, MOMENTUM_MAX_VELOCITY)
}

/// A glide's speed `velocity` once `elapsed` has passed.
pub fn decay(velocity: f64, elapsed: Duration) -> f64 {
    let intervals = elapsed.as_secs_f64() / MOMENTUM_DECAY_INTERVAL.as_secs_f64();
    velocity * MOMENTUM_DECAY.powf(intervals)
}

/// The speed a gesture ending at `at` glides on at, `sample` its last
/// movement's: none for no movement, one measured more than
/// [`GESTURE_END_TIMEOUT`] before the end — the gesture stood still that
/// long, and a still gesture is over — or one slower than
/// [`MOMENTUM_THRESHOLD`]; else the sample's, clamped.
pub fn momentum(sample: Option<Sample>, at: Duration) -> Option<f64> {
    let sample = sample.filter(|sample| at.saturating_sub(sample.at) <= GESTURE_END_TIMEOUT)?;
    let velocity = sample.velocity;
    (velocity.abs() >= MOMENTUM_THRESHOLD).then(|| clamped_for_momentum(velocity))
}

/// The decay's time constant: the time in seconds a glide's speed takes to
/// fall by e (≈ 0.246 s).
fn tau() -> f64 {
    -MOMENTUM_DECAY_INTERVAL.as_secs_f64() / MOMENTUM_DECAY.ln()
}

/// How long a glide starting at `v0` runs before its speed falls below
/// [`MOMENTUM_MIN_VELOCITY`]: none for one already that slow.
pub fn stops_after(v0: f64) -> Duration {
    let speed = v0.abs();
    if speed.is_nan() || speed <= MOMENTUM_MIN_VELOCITY {
        return Duration::ZERO;
    }
    let seconds = tau() * (speed / MOMENTUM_MIN_VELOCITY).ln();
    Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX)
}

/// Where `segment`'s glide is at time `t`: `o0` until `t0`, then on as its
/// speed decays — the distance a decaying speed covers is the time
/// constant times the speed it lost — and still from its stop on.
pub fn offset_at(segment: &Segment, t: Duration) -> f64 {
    let elapsed = t.saturating_sub(segment.t0).min(stops_after(segment.v0));
    segment.o0 + tau() * (segment.v0 - decay(segment.v0, elapsed))
}

/// How far a scroll of `delta` goes with `mods` held:
/// [`FAST_SCROLL_SENSITIVITY`] times farther with Option, else as given.
/// Whether a turn is read at all is the screen's to say
/// ([`Mods::reads_wheel`]).
pub fn amount(delta: f64, mods: Mods) -> f64 {
    if mods.alt {
        delta * FAST_SCROLL_SENSITIVITY
    } else {
        delta
    }
}

/// The whole lines a scroll of `delta` turns on rows of `row_pt` points,
/// with `partial` lines carried from the turns before, and the part of a
/// line it carries on, signed (xterm's `getLinesScrolled`). A row of no
/// height turns no line.
pub fn lines(partial: f64, delta: f64, row_pt: f64) -> (u32, f64) {
    if row_pt.is_nan() || row_pt <= 0.0 {
        return (0, partial);
    }
    let rows = partial + delta / row_pt;
    let whole = rows.trunc();
    (whole.abs() as u32, rows - whole)
}
