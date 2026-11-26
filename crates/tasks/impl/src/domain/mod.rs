//! The board's rules: what a task is, the words its vocabularies use, what a
//! field may hold, how its links behave, and why a change is refused. Pure —
//! no IO, no clock, no randomness, nothing from [`crate::infrastructure`].

pub mod board;
pub mod model;
pub mod refusal;
pub mod relations;
pub mod text;
pub mod view;

#[cfg(test)]
mod support;
