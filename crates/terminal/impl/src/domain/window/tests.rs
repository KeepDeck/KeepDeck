//! The window policy at its limits: 16, 24 and 64 MiB of bodies waiting
//! outside the window, before and after the overload's wait, with the write
//! slot ready, busy with an accepted write, or unavailable as a stopped or
//! refusing disk makes it.
//!
//! What is required: while the disk takes the writes, no held line goes for
//! memory's sake, within the history's depth and the quota. The tests named
//! `a_working_write_…` and `…_of_2430` and `…_of_2431` state it where the
//! policy drops lines now; they fail until it keeps them.

use keepdeck_fsm::Next;
use keepdeck_vt::{LineNo, ProtectedTail};

use super::overload::{self, Overload};
use super::*;

const MIB: u64 = 1024 * 1024;

/// The first protected line: every body here is outside the window.
const TAIL: LineNo = LineNo(1_000_000);

/// Body `n` of one MiB in `state`, lines `10n..=10n + 9`: the lower `n`,
/// the older.
fn body(n: u64, state: BodyState) -> Body {
    Body {
        id: BodyId(n),
        bytes: MIB,
        state,
        refs: vec![LineRef {
            first: LineNo(n * 10),
            last: LineNo(n * 10 + 9),
        }],
        retained: false,
        executable: true,
        trimmable: true,
    }
}

/// `count` unwritten bodies of one MiB from body `from` on, outside the
/// window, with the write slot `write`.
fn bodies(write: WriteState, from: u64, count: u64) -> Facts {
    let mut facts = Facts::new(
        Boundary::Ready(ProtectedTail::Between { first: Some(TAIL) }),
        write,
    );
    facts.bodies = Bodies::from_bodies((from..from + count).map(|n| body(n, BodyState::Unwritten)))
        .expect("one state per body");
    facts
}

/// The bodies waiting are `mib` MiB, for each state of the write slot: one
/// more body, the oldest, in flight when the slot is busy.
fn waiting(mib: u64) -> [Facts; 3] {
    [
        bodies(WriteState::Ready, 0, mib),
        bodies(WriteState::Busy(BodyId(0)), 0, mib + 1),
        bodies(WriteState::Unavailable, 0, mib),
    ]
}

/// The same, overdue or not.
fn overdue(mut facts: Facts, overdue: bool) -> Facts {
    facts.overdue = overdue;
    facts
}

/// Whether `decision` drops held lines.
fn drops(decision: Decision) -> bool {
    matches!(
        decision,
        Decision::Trim { .. } | Decision::MakeRoom { .. } | Decision::Evict { .. }
    )
}

/// Each case `what` whose decision drops lines, listed whole rather than
/// the first alone.
fn dropping<'a>(cases: impl IntoIterator<Item = (String, &'a Facts)>) -> Vec<String> {
    cases
        .into_iter()
        .map(|(what, facts)| (what, decide(facts)))
        .filter(|(_, decision)| drops(*decision))
        .map(|(what, decision)| format!("{what}: {decision:?}"))
        .collect()
}

/// What a write slot ready offers when nothing has to go: the oldest body's
/// write; with it busy or unavailable, nothing.
fn unloading(facts: &Facts) -> Decision {
    match facts.write {
        WriteState::Ready => Decision::Write { body: BodyId(0) },
        WriteState::Busy(_) | WriteState::Unavailable => Decision::Wait,
    }
}

#[test]
fn the_waiting_bytes_are_those_outside_the_window_but_the_body_in_flight() {
    let [ready, busy, stopped] = waiting(16);
    for facts in [&ready, &busy, &stopped] {
        let memory = facts.memory().expect("the boundary is ready");
        assert_eq!(memory.waiting(), 16 * MIB, "{:?}", facts.write);
        assert!(!memory.over_limit());
    }
    let memory = busy.memory().expect("the boundary is ready");
    assert_eq!((memory.beyond_window, memory.in_flight), (17 * MIB, MIB));
    let [ready, ..] = waiting(17);
    let memory = ready.memory().expect("the boundary is ready");
    assert!(memory.over_limit() && !memory.over_last() && !memory.over_most());
    let [ready, ..] = waiting(25);
    let memory = ready.memory().expect("the boundary is ready");
    assert!(memory.over_last() && !memory.over_most());
    let [ready, ..] = waiting(65);
    let memory = ready.memory().expect("the boundary is ready");
    assert!(memory.over_most());
    assert_eq!(memory.excess(), 49 * MIB);
}

#[test]
fn a_written_body_is_released_before_anything_else_is_decided() {
    let mut facts = overdue(bodies(WriteState::Ready, 1, 70), true);
    facts
        .bodies
        .insert(body(0, BodyState::Written))
        .expect("a new body");
    assert_eq!(decide(&facts), Decision::Release { body: BodyId(0) });
}

#[test]
fn up_to_the_allowance_nothing_goes_however_long_the_overload_lasts() {
    for late in [false, true] {
        for facts in waiting(16) {
            let facts = overdue(facts, late);
            assert_eq!(
                decide(&facts),
                unloading(&facts),
                "{:?}, overdue {late}",
                facts.write
            );
        }
    }
}

#[test]
fn over_the_allowance_nothing_goes_before_the_overload_is_overdue() {
    for mib in [17, 24, 25, 64] {
        for facts in waiting(mib) {
            assert_eq!(
                decide(&facts),
                unloading(&facts),
                "{mib} MiB, {:?}",
                facts.write
            );
        }
    }
}

#[test]
fn once_overdue_a_write_ready_that_brings_the_bytes_back_goes_first() {
    // One body less brings 17 MiB back to the allowance, 25 MiB to the
    // last limit.
    for mib in [17, 25] {
        let facts = overdue(bodies(WriteState::Ready, 0, mib), true);
        assert_eq!(
            decide(&facts),
            Decision::Write { body: BodyId(0) },
            "{mib} MiB"
        );
    }
}

#[test]
fn a_stopped_disk_trims_once_overdue_and_never_a_record_on_disk() {
    // No record on disk: as little as brings the bytes back to the
    // allowance, the two oldest bodies.
    let facts = overdue(bodies(WriteState::Unavailable, 0, 18), true);
    assert_eq!(
        decide(&facts),
        Decision::Trim {
            through: LineNo(19),
            incomplete: true,
        }
    );
    // The records on disk are older than every body waiting: no trim
    // reaches past them.
    let mut facts = overdue(bodies(WriteState::Unavailable, 100, 18), true);
    facts.first_recorded = Some(LineNo(0));
    assert_eq!(decide(&facts), Decision::Wait);
}

/// Required, failing now: past the third limit the policy evicts, records on
/// disk included, while the write works — 2430, where the waiting bodies
/// outgrow the writing with nothing slowing the output.
#[test]
fn a_working_write_keeps_every_line_past_the_third_limit() {
    let mut cases = Vec::new();
    for mib in [17, 24, 25, 64, 65] {
        for write in [WriteState::Ready, WriteState::Busy(BodyId(100))] {
            // Each record before body 100 is on disk, its body let go.
            let count = if write == WriteState::Ready { mib } else { mib + 1 };
            let mut facts = bodies(write, 100, count);
            facts.first_recorded = Some(LineNo(0));
            cases.push((format!("{mib} MiB waiting, {write:?}"), facts));
        }
    }
    let dropped = dropping(cases.iter().map(|(what, facts)| (what.clone(), facts)));
    assert!(dropped.is_empty(), "lines a working disk keeps dropped: {dropped:#?}");
}

/// Required, failing now: with the write accepted and busy, once overdue,
/// each decision over the allowance trims — whether the body in flight is
/// still held, or was evicted and its result comes late.
#[test]
fn a_working_write_busy_trims_nothing_however_long_the_overload_lasts() {
    let mut cases = Vec::new();
    // Body 0 in flight is held; body 999's lines went, its result late.
    for (busy, held) in [(BodyId(0), 1), (BodyId(999), 0)] {
        for mib in [17, 24] {
            let facts = overdue(bodies(WriteState::Busy(busy), 0, mib + held), true);
            cases.push((format!("{mib} MiB waiting, {busy:?} in flight"), facts));
        }
    }
    let dropped = dropping(cases.iter().map(|(what, facts)| (what.clone(), facts)));
    assert!(dropped.is_empty(), "lines dropped while the write works: {dropped:#?}");
}

/// Required, failing now: the overload overdue after a second with no
/// write accepted, the policy cuts rather than writes with the slot ready.
#[test]
fn a_working_write_ready_is_chosen_over_a_cut_once_overdue() {
    let decided: Vec<(u64, Decision)> = [18, 26, 51]
        .into_iter()
        .map(|mib| {
            let mut facts = overdue(bodies(WriteState::Ready, 100, mib), true);
            facts.first_recorded = Some(LineNo(0));
            (mib, decide(&facts))
        })
        .collect();
    let written: Vec<(u64, Decision)> = decided
        .iter()
        .map(|(mib, _)| (*mib, Decision::Write { body: BodyId(100) }))
        .collect();
    assert_eq!(decided, written, "the oldest body written at each size");
}

/// `event` told to `state`, which takes what it moves to.
fn step(state: &mut Overload, event: overload::Event) {
    let Next { state: next, .. } = overload::update(state, event);
    if let Some(next) = next {
        *state = next;
    }
}

/// Required, failing now — 2430: output faster than the writing grows the
/// bodies waiting while each write is accepted and done; the overload's
/// wait never passes, as the packing goes on. Past 64 MiB the policy evicts
/// down to 16 MiB, every record on disk with it, as they are older than the
/// bodies waiting.
#[test]
fn the_growth_of_2430_loses_no_line_while_the_disk_takes_the_writes() {
    let mut overload = Overload::default();
    let mut dropped = Vec::new();
    for mib in (16..=72).step_by(4) {
        let mut facts = bodies(WriteState::Busy(BodyId(100)), 100, mib + 1);
        facts.first_recorded = Some(LineNo(0));
        let memory = facts.memory().expect("the boundary is ready");
        step(
            &mut overload,
            if memory.overloaded() {
                overload::Event::Over
            } else {
                overload::Event::Within
            },
        );
        // A body packed outside the window since the last look.
        step(&mut overload, overload::Event::Progress);
        facts.overdue = overload.overdue();
        dropped.extend(dropping([(format!("{mib} MiB waiting"), &facts)]));
    }
    assert!(dropped.is_empty(), "records on disk the write kept dropped: {dropped:#?}");
}

/// Required, failing now — 2431: a second passes with no write accepted
/// and no body packed outside the window, ~51 MiB waiting. The policy
/// evicts, then, the eviction having taken every record and no progress
/// since, trims on each look while the next write is busy.
#[test]
fn the_overload_of_2431_loses_no_line_while_the_disk_takes_the_writes() {
    let mut overload = Overload::default();
    step(&mut overload, overload::Event::Over);
    // Output finds the bodies over again: no progress.
    step(&mut overload, overload::Event::Over);
    step(&mut overload, overload::Event::Passed { wait: 0 });
    assert!(overload.overdue());
    let mut first = bodies(WriteState::Ready, 100, 51);
    first.first_recorded = Some(LineNo(0));
    first.overdue = overload.overdue();
    // The write accepted is busy: it is no progress until written and let
    // go of, so the overload stays overdue. As 2431 found it, the eviction
    // took every record: none bars a trim.
    step(&mut overload, overload::Event::Over);
    let mut then = bodies(WriteState::Busy(BodyId(400)), 400, 19);
    then.overdue = overload.overdue();
    assert!(then.overdue, "an accepted write is no progress");
    let dropped = dropping([
        ("51 MiB waiting, the write ready".to_string(), &first),
        ("18 MiB waiting, the next write busy".to_string(), &then),
    ]);
    assert!(dropped.is_empty(), "lines dropped while the disk works: {dropped:#?}");
}
