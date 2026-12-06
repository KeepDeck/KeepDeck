//! Fuzzing and properties: what a program may send, as proptest strategies
//! (`streams`), the step runner that checks the grid invariants after every
//! step (`run`), and the properties themselves (`tests`, the only file here
//! that writes or reads files).

mod run;
mod streams;
mod tests;

pub(crate) use run::feed;
