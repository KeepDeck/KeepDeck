//! What a provider says of a limit. Instants are milliseconds since the
//! epoch.

/// One limit window of an agent, told from every other by all of this.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LimitWindow {
    pub agent: String,
    /// How long the window lasts; none for a plan's limit, which names no
    /// length.
    pub length_ms: Option<i64>,
    /// What the limit covers, where it is not everything — a model.
    pub scope: Option<String>,
    pub filed: Filed,
}

/// What tells like windows of one report apart.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Filed {
    /// The provider's own name for the limit.
    Meter(String),
    /// Where it names none: the window's place among those like it.
    Position(u64),
}

/// A date on the reader's calendar, in order of time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: i16,
    pub month: u8,
    pub day: u8,
}

/// One reading of a window, on the day it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub window: LimitWindow,
    pub day: Day,
    pub peak: Peak,
}

/// How much of a window was used, and when that was read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    /// 0 to 100.
    pub used_pct: f64,
    pub at: i64,
    /// When the window it was read in ends, where the provider says.
    pub resets_at: Option<i64>,
}
