//! The board's rules: what a task is, the words its vocabularies use, what a
//! field may hold, how its links behave, and why a change is refused. Pure —
//! no IO, no clock, no randomness, nothing from [`crate::infrastructure`].

pub mod blockers;
pub mod board;
pub mod change;
pub mod check;
pub mod create;
pub mod diff;
pub mod family;
pub mod hand_in;
pub mod hold;
pub mod ladder;
pub mod log;
pub mod machine;
pub mod matches;
pub mod mentions;
pub mod model;
pub mod moves;
pub mod news;
pub mod offer;
pub mod order;
pub mod read;
pub mod refusal;
pub mod relations;
pub mod text;
pub mod transfer;
pub mod view;

#[cfg(test)]
pub(crate) mod support;
