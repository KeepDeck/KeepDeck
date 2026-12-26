//! The limits an agent's provider sets: how much of each window is used, as
//! its provider reported it. The rules are `domain`, pure; the machine at
//! work, its file and the reader's calendar are `infrastructure`.

pub mod domain;
pub mod infrastructure;
