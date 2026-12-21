//! The window policy at its limits: 16, 24 and 64 MiB of bodies waiting
//! outside the window, before and after the overload's wait, with the write
//! slot ready, busy with an accepted write, or unavailable.
//!
//! These are the policy's decisions on one set of facts. A slot's state does
//! not tell whether the disk works: a busy slot is a write accepted with no
//! answer yet, a ready one may still wait for the budget, an unavailable one
//! may wait for the history's readiness. Whether a working disk keeps every
//! line is a matter of progress over time, for the flow's control to show,
//! not for these tests.

use keepdeck_vt::{LineNo, ProtectedTail};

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

/// What the slot offers when nothing has to go: the oldest body's write
/// when it is ready; nothing when it is busy or unavailable.
fn unloading(facts: &Facts) -> Decision {
    match facts.write {
        WriteState::Ready => Decision::Write { body: BodyId(0) },
        WriteState::Busy(_) | WriteState::Unavailable => Decision::Wait,
    }
}

#[test]
fn the_waiting_bytes_are_those_outside_the_window_but_the_body_in_flight() {
    let [ready, busy, unavailable] = waiting(16);
    for facts in [&ready, &busy, &unavailable] {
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
fn up_to_the_third_limit_nothing_goes_before_the_overload_is_overdue() {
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
fn once_overdue_a_write_that_alone_brings_the_bytes_back_goes_before_a_cut() {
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
fn once_overdue_with_no_record_on_disk_a_trim_takes_as_little_as_brings_the_bytes_back() {
    // 2 MiB over the allowance: the two oldest bodies.
    let facts = overdue(bodies(WriteState::Unavailable, 0, 18), true);
    assert_eq!(
        decide(&facts),
        Decision::Trim {
            through: LineNo(19),
            incomplete: true,
        }
    );
}

/// The memory's guard, with no write to take the bodies and every record on
/// disk older than them: once overdue, the records stay up to the last
/// limit; past it the oldest history goes, records included, down to the
/// allowance; past the third limit it goes, overdue or not.
#[test]
fn with_no_write_to_take_them_the_records_stay_to_the_last_limit_and_go_past_it() {
    let at = |mib, late| {
        let mut facts = overdue(bodies(WriteState::Unavailable, 100, mib), late);
        facts.first_recorded = Some(LineNo(0));
        facts
    };
    assert_eq!(decide(&at(24, true)), Decision::Wait, "24 MiB overdue");
    // 9 MiB over the allowance: bodies 100 to 108, and every record before.
    assert_eq!(
        decide(&at(25, true)),
        Decision::Evict {
            through: LineNo(1089),
        },
        "25 MiB overdue"
    );
    assert_eq!(decide(&at(64, false)), Decision::Wait, "64 MiB");
    // 49 MiB over: bodies 100 to 148.
    assert_eq!(
        decide(&at(65, false)),
        Decision::Evict {
            through: LineNo(1489),
        },
        "65 MiB"
    );
}

/// An eviction never reaches the protected tail. The bodies the tail holds
/// do not wait, however big; and when what lies below cannot free enough,
/// nothing goes rather than the tail.
#[test]
fn an_eviction_ends_before_the_protected_tail() {
    let tailed = |first: u64, bodies: Vec<Body>| {
        let mut facts = Facts::new(
            Boundary::Ready(ProtectedTail::Between {
                first: Some(LineNo(first)),
            }),
            WriteState::Unavailable,
        );
        facts.bodies = Bodies::from_bodies(bodies).expect("one state per body");
        facts
    };
    let unwritten = |range: std::ops::Range<u64>| range.map(|n| body(n, BodyState::Unwritten));
    // 65 MiB below line 650, 100 MiB the tail holds from it on.
    let facts = tailed(650, unwritten(0..165).collect());
    let memory = facts.memory().expect("the boundary is ready");
    assert_eq!((memory.waiting(), memory.protected), (65 * MIB, 100 * MIB));
    assert_eq!(
        decide(&facts),
        Decision::Evict {
            through: LineNo(489),
        }
    );
    // 10 MiB below line 100 a cut frees, 55 MiB no line holds — counted, no
    // cut frees them — and 100 MiB the tail holds.
    let mut held: Vec<Body> = unwritten(0..10).collect();
    held.extend(unwritten(1_000..1_055).map(|body| Body {
        refs: Vec::new(),
        ..body
    }));
    held.extend(unwritten(10..110));
    let facts = tailed(100, held);
    let memory = facts.memory().expect("the boundary is ready");
    assert_eq!((memory.waiting(), memory.protected), (65 * MIB, 100 * MIB));
    assert_eq!(decide(&facts), Decision::Wait, "the tail stays");
}
