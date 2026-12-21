//! The window policy at its limits: 16, 24 and 64 MiB of bodies waiting
//! outside the window, before and after the overload's wait, with the write
//! slot ready, busy with an accepted write, or unavailable; and where a
//! cleanup the person asks for stops.
//!
//! These are the policy's decisions on one set of facts. A slot's state does
//! not tell whether the disk works: a busy slot is a write accepted with no
//! answer yet, a ready one may still wait for the budget, an unavailable one
//! may wait for the history's readiness. Whether a working disk keeps every
//! line is a matter of progress over time, for the flow's control to show,
//! not for these tests.

use keepdeck_vt::{HeldRecord, LineNo, ProtectedTail};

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

/// The oldest body of those waiting where a write may be chosen: its
/// number is neither 0 nor that of its first line, 20, so a write names
/// the body and the line apart.
const OLDEST: u64 = 2;

/// The bodies waiting are `mib` MiB from body [`OLDEST`] on, for each state
/// of the write slot: one more body, the oldest, in flight when the slot is
/// busy.
fn waiting(mib: u64) -> [Facts; 3] {
    [
        bodies(WriteState::Ready, OLDEST, mib),
        bodies(WriteState::Busy(BodyId(OLDEST)), OLDEST, mib + 1),
        bodies(WriteState::Unavailable, OLDEST, mib),
    ]
}

/// The same, overdue or not.
fn overdue(mut facts: Facts, overdue: bool) -> Facts {
    facts.overdue = overdue;
    facts
}

/// What the slot offers when nothing has to go: the oldest body's write,
/// by its first held line, when it is ready; nothing when it is busy or
/// unavailable.
fn unloading(facts: &Facts) -> Decision {
    match facts.write {
        WriteState::Ready => Decision::Write {
            body: BodyId(OLDEST),
            first: LineNo(20),
        },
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
    assert_eq!(
        decide(&facts),
        Decision::Release {
            body: BodyId(0),
            first: LineNo(0),
        }
    );
}

#[test]
fn a_release_applied_is_followed_by_the_next_write_on_the_same_facts() {
    let mut facts = bodies(WriteState::Ready, OLDEST, 16);
    facts
        .bodies
        .insert(body(0, BodyState::Written))
        .expect("a new body");
    let before = facts.memory().expect("the boundary is ready").waiting();
    assert_eq!(
        decide(&facts),
        Decision::Release {
            body: BodyId(0),
            first: LineNo(0),
        }
    );
    facts.released(BodyId(0));
    assert_eq!(
        facts.memory().expect("the boundary is ready").waiting(),
        before - MIB,
        "the body released waits no more"
    );
    assert_eq!(
        after_release(&facts),
        Some((BodyId(OLDEST), LineNo(20))),
        "the oldest body's write, by its first line"
    );
}

#[test]
fn after_a_release_nothing_but_a_write_is_done_on_the_same_facts() {
    // Another written body: its release goes first, on the facts gathered
    // anew.
    let mut facts = bodies(WriteState::Ready, OLDEST, 16);
    for n in [0, 1] {
        facts
            .bodies
            .insert(body(n, BodyState::Written))
            .expect("a new body");
    }
    facts.released(BodyId(0));
    assert!(matches!(decide(&facts), Decision::Release { body: BodyId(1), .. }));
    assert_eq!(after_release(&facts), None, "the other release waits");
    // The slot busy or not open: no write.
    for write in [WriteState::Busy(BodyId(OLDEST)), WriteState::Unavailable] {
        let mut facts = bodies(write, OLDEST, 16);
        facts
            .bodies
            .insert(body(0, BodyState::Written))
            .expect("a new body");
        facts.released(BodyId(0));
        assert_eq!(after_release(&facts), None, "{write:?}");
    }
    // Past the third limit an eviction is decided: it waits as well.
    let mut facts = bodies(WriteState::Ready, OLDEST, 70);
    facts
        .bodies
        .insert(body(0, BodyState::Written))
        .expect("a new body");
    facts.released(BodyId(0));
    assert!(matches!(decide(&facts), Decision::Evict { .. }));
    assert_eq!(after_release(&facts), None, "the eviction waits");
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
    // last limit. The oldest body goes, by its first held line.
    for mib in [17, 25] {
        let facts = overdue(bodies(WriteState::Ready, OLDEST, mib), true);
        assert_eq!(
            decide(&facts),
            Decision::Write {
                body: BodyId(OLDEST),
                first: LineNo(20),
            },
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

/// A record on the disk holding lines `first..=last`.
fn record(first: u64, last: u64) -> HeldRecord {
    HeldRecord {
        first: LineNo(first),
        last: LineNo(last),
        bytes: 1,
    }
}

/// The records `records`, the oldest first, and the first line in memory
/// alone, if any.
fn held(records: Vec<HeldRecord>, first_unrecorded: Option<u64>) -> HeldRecords {
    HeldRecords {
        records,
        trim_before: None,
        first_unrecorded: first_unrecorded.map(LineNo),
    }
}

/// A tail whose rows end inside the block from `first` on.
fn crossing(first: u64) -> ProtectedTail {
    ProtectedTail::Crossing {
        first: LineNo(first),
    }
}

/// A cleanup goes up to the protected tail and no further: the record at
/// it stays, a cut there is no partial one. With nothing protected, every
/// record goes; with no record, nothing does.
#[test]
fn a_cleanup_stops_before_the_protected_tail() {
    let records = || vec![record(0, 255), record(256, 511), record(512, 767)];
    assert_eq!(
        clearing(crossing(512), &held(records(), None)),
        Clearing {
            through: Some(LineNo(511)),
            kept: false,
        }
    );
    assert_eq!(
        clearing(ProtectedTail::Between { first: None }, &held(records(), None)),
        Clearing {
            through: Some(LineNo(767)),
            kept: false,
        }
    );
    assert_eq!(
        clearing(crossing(0), &held(records(), None)),
        Clearing {
            through: None,
            kept: false,
        },
        "the tail holds every record"
    );
    assert_eq!(
        clearing(crossing(512), &held(Vec::new(), Some(0))),
        Clearing {
            through: None,
            kept: false,
        },
        "nothing on the disk"
    );
}

/// A record that reaches the tail stays whole: the cut ends at the last
/// record wholly below it, never inside a record — one whose fragments
/// another record lies between included.
#[test]
fn a_cleanup_splits_no_record() {
    assert_eq!(
        clearing(crossing(512), &held(vec![record(0, 255), record(256, 700)], None)),
        Clearing {
            through: Some(LineNo(255)),
            kept: false,
        },
        "the record reaching the tail stays"
    );
    // The first record's fragments hold 0–100 and 300–511; the second lies
    // between them.
    let joined = vec![record(0, 511), record(101, 299), record(512, 767)];
    assert_eq!(
        clearing(crossing(600), &held(joined.clone(), None)),
        Clearing {
            through: Some(LineNo(511)),
            kept: false,
        }
    );
    assert_eq!(
        clearing(crossing(400), &held(joined, None)),
        Clearing {
            through: None,
            kept: true,
        },
        "the joined record reaches the tail: nothing goes, records stay below it"
    );
}

/// Nothing in memory alone goes: the cut ends before the oldest unrecorded
/// line, and the records behind it that stay below the tail are told kept.
#[test]
fn a_cleanup_drops_nothing_in_memory_alone() {
    assert_eq!(
        clearing(crossing(1_024), &held(vec![record(0, 255), record(512, 767)], Some(256))),
        Clearing {
            through: Some(LineNo(255)),
            kept: true,
        }
    );
    assert_eq!(
        clearing(crossing(1_024), &held(vec![record(256, 511)], Some(0))),
        Clearing {
            through: None,
            kept: true,
        },
        "the oldest lines in memory alone"
    );
    assert_eq!(
        clearing(crossing(1_024), &held(vec![record(0, 255), record(256, 511)], Some(512))),
        Clearing {
            through: Some(LineNo(511)),
            kept: false,
        },
        "the lines in memory alone are newer than every record"
    );
}
