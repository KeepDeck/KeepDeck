use super::super::super::tests::store_of;
use super::super::tests::recorded_store;
use super::super::{Attempt, Spill};
use super::packed_store;
use crate::lines::block::tests::{corrupt, Corruption};
use crate::lines::block::Block;
use crate::lines::LineStore;
use crate::Reserve;

const RESERVE: Reserve = Reserve {
    session: 300,
    generation: 301,
    id: 302,
};

/// Its lines set aside, as a frame that wipes the history begins.
fn aside(mut store: LineStore) -> LineStore {
    store.set_aside(256);
    store
}

/// Its one block taken to be written.
fn issued() -> LineStore {
    let mut store = packed_store(256);
    let job = store.take_spill_job(RESERVE, 0);
    assert!(job.is_some(), "the block is issued");
    store
}

/// Its one block, held or set aside.
fn only(store: &mut LineStore) -> &mut Block {
    match &mut store.pending {
        Some(pending) => &mut pending.blocks[0],
        None => &mut store.blocks[0],
    }
}

fn mark_refused(store: &mut LineStore) {
    corrupt(only(store), Corruption::MarkRefused);
}

/// The spill cell put on its one block.
fn occupy_cell(store: &mut LineStore) {
    store.spill = Some(Spill {
        identity: Attempt {
            made: only(store).made,
            attempt: store.attempt,
            reserve: RESERVE,
        },
    });
}

/// What [`LineStore::check`] says of a refused mark and of a spill cell on a
/// block that can have neither, each store valid until then.
#[test]
fn check_finds_a_refused_mark_and_a_spill_cell_out_of_place() {
    let recorded = || recorded_store(RESERVE).0;
    let after_recording = |_: u64| "block 0 is refused after recording".to_string();
    let not_packed = |_: u64| "block 0 is refused without a packed body".to_string();
    let on_refused = |made: u64| format!("spill cell points to a refused block {made}");
    let on_recorded = |made: u64| format!("spill cell points to a recorded block {made}");
    type Case = (
        &'static str,
        LineStore,
        fn(&mut LineStore),
        fn(u64) -> String,
    );
    let cases: [Case; 7] = [
        ("recorded", recorded(), mark_refused, after_recording),
        (
            "recorded, aside",
            aside(recorded()),
            mark_refused,
            after_recording,
        ),
        ("closed", store_of(256), mark_refused, not_packed),
        (
            "closed, aside",
            aside(store_of(256)),
            mark_refused,
            not_packed,
        ),
        ("issued", issued(), mark_refused, on_refused),
        ("issued, aside", aside(issued()), mark_refused, on_refused),
        ("recorded, a cell", recorded(), occupy_cell, on_recorded),
    ];
    for (what, mut store, spoil, error) in cases {
        let made = only(&mut store).made;
        assert_eq!(store.check(), Ok(()), "{what}: valid until then");
        spoil(&mut store);
        assert_eq!(store.check(), Err(error(made)), "{what}");
    }
}
