//! The limits' rules. Pure: no IO, no clock, no calendar of its own —
//! `tests/domain_is_pure.rs` holds it to that.
//!
//! - [`reading`] — a limit window, a reading of it, and a day's highest;
//! - [`peaks`] — the machine that keeps every day's highest for good;
//! - [`account`] — what is known of an agent's account, and how a report
//!   changes it;
//! - [`activity`] — whether a pane's word on the limits is news;
//! - [`readings`] — when the limits are read, and what is kept of it;
//! - [`window`] — where a window lies on the calendar;
//! - [`series`] — its readings over time, and where one run of it ends;
//! - [`slots`] — which windows are one limit, though its meter changed;
//! - [`forecast`] — whether it lasts until its reset;
//! - [`burn`] — how it was used up, and where its pace takes it;
//! - [`judgement`] — what is said of every known limit at one instant;
//! - [`standing`] — the same for whoever shows it, with all there is to show;
//! - [`alarms`] — the machine that tells of a limit about to run out;
//! - [`pause`] — how long to wait before a failed step is tried again;
//! - [`port`] — what the limits need from the world.

pub mod account;
pub mod activity;
pub mod alarms;
pub mod burn;
pub mod forecast;
pub mod judgement;
pub mod pause;
pub mod peaks;
pub mod port;
pub mod reading;
pub mod readings;
pub mod series;
pub mod slots;
pub mod standing;
pub mod window;
