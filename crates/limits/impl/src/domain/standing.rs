//! How every agent's limits stand at one instant, for whoever shows them:
//! values and what follows from the time, judged once. Whoever words a
//! countdown counts from the same instant.

use super::account::{Extra, Part};
use super::burn::Burn;
use super::forecast::Forecast;
use super::reading::LimitWindow;
use super::window::Period;

#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    /// Only ever higher: of two that cross on their way, the higher holds.
    pub number: u64,
    /// The instant it was judged at.
    pub at: i64,
    pub agents: Vec<AgentStanding>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentStanding {
    pub agent: String,
    /// When the account was last reported.
    pub reported_at: i64,
    /// That is too long ago to be sure of.
    pub old: bool,
    pub account: AccountStanding,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AccountStanding {
    Reported { windows: Vec<WindowStanding>, extra: Option<ExtraStanding> },
    /// Billed by use: such an account has no windows.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExtraStanding {
    pub extra: Extra,
    /// Read too long ago to be sure of, though the account may be new.
    pub old: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowStanding {
    /// The same for as long as the limit is known, though its provider may
    /// come to name it otherwise.
    pub limit: LimitWindow,
    pub period: Period,
    pub used_pct: f64,
    /// When this window was read: before its account was reported, if the
    /// report named others alone.
    pub read_at: i64,
    /// That is too long ago to be sure of.
    pub old: bool,
    pub parts: Vec<Part>,
    /// Its reset has passed, and what it says is of the run before.
    pub over: bool,
    pub forecast: Forecast,
    pub burn: Burn,
}
