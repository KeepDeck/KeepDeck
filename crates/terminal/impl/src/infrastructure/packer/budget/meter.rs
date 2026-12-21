//! How long the shared budget stood each way, in a bench build only: the time
//! between its events, by what held the head of its queue back
//! ([`Standing`]), by the slots taken and with the bytes reserved.
//!
//! The time is the budget's, not a request's: each moment is counted once,
//! under one standing, however many requests wait, so the standings' times
//! add up to the window measured. That window begins at the budget's first
//! event. Fixed sums, one clock read and one addition an event; nothing is
//! kept per request and nothing is told from here.

use std::array;
use std::fmt::Write;
use std::time::Instant;

use crate::domain::packing::{Packing, Standing, MAX_RESERVATIONS};
use crate::infrastructure::packer::write_cost::nanos;

/// The standings by the names they are told under, in [`row`]'s order.
const NAMES: [&str; 6] = ["nobody", "slots", "large", "bytes", "woken_only", "woken_more"];

fn row(standing: Standing) -> usize {
    match standing {
        Standing::Nobody => 0,
        Standing::Slots => 1,
        Standing::Large => 2,
        Standing::Bytes => 3,
        Standing::Woken { next: false } => 4,
        Standing::Woken { next: true } => 5,
    }
}

/// The time spent in one standing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Share {
    /// How often the budget came to stand so from standing another way.
    entries: u64,
    /// Its time by how many slots were taken, 0 to all.
    slots_ns: [u64; MAX_RESERVATIONS + 1],
    /// The bytes reserved, times how long they were.
    byte_ns: u128,
}

impl Share {
    fn ns(&self) -> u64 {
        self.slots_ns.iter().sum()
    }
}

/// The sums over one window of time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Totals {
    /// Events the budget took.
    events: u64,
    /// Wakes it sent out.
    wakes: u64,
    shares: [Share; NAMES.len()],
}

impl Totals {
    /// What came since `told`.
    fn since(&self, told: &Totals) -> Totals {
        Totals {
            events: self.events - told.events,
            wakes: self.wakes - told.wakes,
            shares: array::from_fn(|at| {
                let (now, told) = (&self.shares[at], &told.shares[at]);
                Share {
                    entries: now.entries - told.entries,
                    slots_ns: array::from_fn(|taken| now.slots_ns[taken] - told.slots_ns[taken]),
                    byte_ns: now.byte_ns - told.byte_ns,
                }
            }),
        }
    }

    /// The sums as `name=value` words, each name after `prefix`: the window's
    /// length, the events and the wakes, then for each standing its time in
    /// ms, how often it was entered, the bytes reserved on average over that
    /// time in KiB, and that time by the slots taken, 0 to all, in ms.
    pub(crate) fn fields(&self, prefix: &str) -> String {
        let ms = |ns: u64| ns as f64 / 1e6;
        let window: u64 = self.shares.iter().map(Share::ns).sum();
        let mut told = format!(
            "{prefix}window_ms={:.1} {prefix}events={} {prefix}wakes={}",
            ms(window),
            self.events,
            self.wakes,
        );
        for (name, share) in NAMES.iter().zip(&self.shares) {
            let ns = share.ns();
            let used = if ns == 0 { 0.0 } else { share.byte_ns as f64 / ns as f64 / 1024.0 };
            let by_slots = share.slots_ns.map(|ns| format!("{:.1}", ms(ns))).join(",");
            let _ = write!(
                told,
                " {prefix}{name}_ms={:.1} {prefix}{name}_entries={} {prefix}{name}_used_kib={used:.1} {prefix}{name}_by_slots_ms={by_slots}",
                ms(ns),
                share.entries,
            );
        }
        told
    }
}

/// The sums read at one moment, with the bounds of the windows they cover.
pub(crate) struct Reading {
    /// The budget's first event: `all` covers from it to `to`.
    pub(crate) began: Instant,
    /// The reading before, or `began`: `step` covers from it to `to`.
    pub(crate) from: Instant,
    pub(crate) to: Instant,
    pub(crate) all: Totals,
    pub(crate) step: Totals,
}

/// How the budget stands since the last moment counted.
#[derive(Clone, Copy)]
struct Now {
    since: Instant,
    standing: Standing,
    taken: usize,
    used: u64,
}

#[derive(Default)]
pub(super) struct Meter {
    began: Option<Instant>,
    now: Option<Now>,
    sums: Totals,
    told: Totals,
    told_at: Option<Instant>,
}

impl Meter {
    /// An event left the budget as `packing` at `at`, sending `wakes` out:
    /// the time up to it goes to how the budget stood before.
    pub(super) fn observe(&mut self, at: Instant, packing: &Packing, wakes: usize) {
        self.charge(at);
        self.began.get_or_insert(at);
        self.sums.events += 1;
        self.sums.wakes += wakes as u64;
        let standing = packing.standing();
        if self.now.is_none_or(|now| now.standing != standing) {
            self.sums.shares[row(standing)].entries += 1;
        }
        self.now = Some(Now {
            since: at,
            standing,
            taken: packing.reserved_count(),
            used: packing.used_bytes(),
        });
    }

    /// The sums up to `at`, and what came since the last reading; none
    /// before the first event.
    pub(super) fn read(&mut self, at: Instant) -> Option<Reading> {
        let began = self.began?;
        self.charge(at);
        let step = self.sums.since(&self.told);
        self.told = self.sums;
        Some(Reading {
            began,
            from: self.told_at.replace(at).unwrap_or(began),
            to: at,
            all: self.sums,
            step,
        })
    }

    fn charge(&mut self, at: Instant) {
        let Some(now) = &mut self.now else {
            return;
        };
        let ns = nanos(now.since, at);
        let share = &mut self.sums.shares[row(now.standing)];
        share.slots_ns[now.taken] += ns;
        share.byte_ns += u128::from(now.used) * u128::from(ns);
        now.since = at;
    }
}

#[cfg(test)]
mod tests;
