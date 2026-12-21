//! The room of the shared budget, at its bounds.

use super::*;

const EMPTY: Load = Load { slots: 0, bytes: 0 };

/// Session `session` asks `state` for `estimate` bytes: whether they were
/// granted.
fn ask(state: &mut Packing, session: u64, estimate: u64) -> bool {
    let next = update(
        state,
        Event::Reserve {
            sender: Sender {
                session: SessionId(session),
                generation: 0,
            },
            kind: Kind::Write,
            estimate,
            priority: Priority::Background,
        },
    );
    if let Some(next) = next.state {
        *state = next;
    }
    next.effects
        .iter()
        .any(|effect| matches!(effect, Effect::Reserved { .. }))
}

#[test]
fn room_ends_at_the_last_slot_and_the_last_byte() {
    let last_slot = Load {
        slots: MAX_RESERVATIONS - 1,
        bytes: 7,
    };
    let full = last_slot.with(1).expect("the last slot is free");
    assert_eq!(
        full,
        Load {
            slots: MAX_RESERVATIONS,
            bytes: 8,
        }
    );
    assert_eq!(full.with(0), None, "no slot, however little is asked");
    let one = EMPTY.with(1).expect("an empty budget");
    assert!(one.with(MAX_RESERVED_BYTES - 1).is_some(), "the last byte");
    assert_eq!(one.with(MAX_RESERVED_BYTES), None, "one byte over");
}

#[test]
fn a_job_above_the_whole_sum_fits_alone_and_nothing_beside_it() {
    let large = MAX_RESERVED_BYTES + 1;
    let alone = EMPTY.with(large).expect("an empty budget takes any size");
    assert_eq!(alone.with(0), None, "nothing beside it");
    let one = EMPTY.with(1).expect("an empty budget");
    assert_eq!(one.with(large), None, "not beside another");
    // A sum past what is counted is no room, not a small sum.
    let most = EMPTY.with(u64::MAX).expect("an empty budget takes any size");
    assert_eq!(most.with(1), None);
    assert_eq!(one.with(u64::MAX), None);
}

#[test]
fn requests_are_granted_one_after_another_as_the_load_counts_them_in() {
    let half = MAX_RESERVED_BYTES / 2;
    for estimates in [
        vec![1; MAX_RESERVATIONS + 1],
        vec![half, half, 1],
        vec![half, half + 1],
        vec![MAX_RESERVED_BYTES + 1, 1],
        vec![1, u64::MAX],
    ] {
        let mut state = Packing::new();
        let mut load = Some(state.load());
        for (session, estimate) in estimates.iter().enumerate() {
            load = load.and_then(|load| load.with(*estimate));
            let granted = ask(&mut state, session as u64, *estimate);
            assert_eq!(granted, load.is_some(), "{estimates:?}, the request {session}");
            if let Some(load) = load {
                assert_eq!(state.load(), load, "{estimates:?}, the request {session}");
            }
        }
        assert_eq!(load, None, "{estimates:?}: the last one waits");
    }
}
