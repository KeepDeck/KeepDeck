use super::super::super::tests::store_of;
use super::super::tests::store_issued;
use super::packed_store;
use crate::lines::block::tests::{corrupt, Corruption};
use crate::lines::LineStore;
use crate::{Finished, Reserve};

fn recorded_store() -> LineStore {
    let mut store = packed_store(256);
    let (job, receipt) = store_issued(
        &mut store,
        Reserve {
            session: 300,
            generation: 301,
            id: 302,
        },
        0,
    );
    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    drop(job);
    store
}

#[test]
fn refused_mark_on_a_held_recorded_block_is_rejected() {
    let mut store = recorded_store();
    store.check().expect("the valid state passes");
    corrupt(&mut store.blocks[0], Corruption::MarkRefused);
    assert_eq!(
        store.check().expect_err("the refused mark is rejected"),
        "block 0 is refused after recording"
    );
}

#[test]
fn refused_mark_on_a_pending_recorded_block_is_rejected() {
    let mut store = recorded_store();
    store.set_aside(256);
    store.check().expect("the valid pending state passes");
    corrupt(
        &mut store.pending.as_mut().expect("the pending history").blocks[0],
        Corruption::MarkRefused,
    );
    assert_eq!(
        store.check().expect_err("the refused mark is rejected"),
        "block 0 is refused after recording"
    );
}

#[test]
fn refused_mark_on_a_held_closed_block_is_rejected() {
    let mut store = store_of(256);
    store.check().expect("the valid state passes");
    corrupt(&mut store.blocks[0], Corruption::MarkRefused);
    assert_eq!(
        store.check().expect_err("the refused mark is rejected"),
        "block 0 is refused without a packed body"
    );
}

#[test]
fn refused_mark_on_a_pending_closed_block_is_rejected() {
    let mut store = store_of(256);
    store.set_aside(256);
    store.check().expect("the valid pending state passes");
    corrupt(
        &mut store.pending.as_mut().expect("the pending history").blocks[0],
        Corruption::MarkRefused,
    );
    assert_eq!(
        store.check().expect_err("the refused mark is rejected"),
        "block 0 is refused without a packed body"
    );
}

#[test]
fn active_cell_on_a_held_refused_block_is_rejected() {
    let mut store = packed_store(256);
    let job = store
        .take_spill_job(
            Reserve {
                session: 310,
                generation: 311,
                id: 312,
            },
            0,
        )
        .expect("the block is issued");
    let made = job.identity.made;
    store.check().expect("the valid state passes");
    corrupt(&mut store.blocks[0], Corruption::MarkRefused);
    assert_eq!(
        store.check().expect_err("the active cell is rejected"),
        format!("spill cell points to a refused block {made}")
    );
}

#[test]
fn active_cell_on_a_pending_refused_block_is_rejected() {
    let mut store = packed_store(256);
    let job = store
        .take_spill_job(
            Reserve {
                session: 320,
                generation: 321,
                id: 322,
            },
            0,
        )
        .expect("the block is issued");
    let made = job.identity.made;
    store.set_aside(256);
    store.check().expect("the valid pending state passes");
    corrupt(
        &mut store.pending.as_mut().expect("the pending history").blocks[0],
        Corruption::MarkRefused,
    );
    assert_eq!(
        store.check().expect_err("the active cell is rejected"),
        format!("spill cell points to a refused block {made}")
    );
}
