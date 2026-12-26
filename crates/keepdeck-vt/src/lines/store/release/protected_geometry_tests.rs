use std::sync::Arc;

use super::tests::{accept_record, accepted_store_sections, let_go, simple_row, Sections};
use crate::lines::block::tests::recorded_of;
use crate::lines::line::{pack_cells, Shape};
use crate::lines::pack::{pack, PackJob, Source};
use crate::lines::store::tests::row_of;
use crate::lines::store::WindowOutcome;
use crate::lines::tests::pack_all;
use crate::lines::{Closed, GeometryLine, LineNo, LineStore};
use crate::record::load;
use crate::{Finished, Reserve, Row};

fn shaped_row(number: u64, variant: u64) -> Row {
    let cells = 4 + usize::try_from((number + variant) % 4).expect("a small cell count");
    let row = simple_row(number, cells);
    let continues = (number + variant).is_multiple_of(5);
    Row::of(row.cells().to_vec(), continues)
}

fn shaped_line(number: u64, variant: u64) -> (Vec<Row>, Option<u32>) {
    (vec![shaped_row(number, variant)], Some(1))
}

fn expected_shape(number: u64, variant: u64) -> (u32, u16, bool) {
    let cells = 4 + u32::try_from((number + variant) % 4).expect("a small cell count");
    (
        cells,
        u16::try_from(cells).expect("a small cell width"),
        (number + variant).is_multiple_of(5),
    )
}

#[test]
fn geometry_line_shapes_keep_cells_unit_width_and_flags() {
    let shape = Shape::from(GeometryLine {
        cells: pack_cells(5, true),
        width: 7,
        continues: true,
        filled: true,
        arrival: 1,
    });
    assert_eq!(
        (
            shape.cells(),
            shape.has_unit(),
            shape.width(),
            shape.continues(),
            shape.filled()
        ),
        (5, true, 7, true, true)
    );
}

#[test]
fn verified_geometry_is_protected_with_its_body_and_survives_fills() {
    let reserve = Reserve {
        session: 201,
        generation: 202,
        id: 203,
    };
    let (mut store, sections) =
        accepted_store_sections(8, |number| shaped_line(number, 0), reserve);
    let made = store.blocks[0].made;
    let expected: Vec<Shape> = (0..256).map(|index| store.blocks[0].shape(index)).collect();
    for (index, shape) in expected.iter().enumerate() {
        let (cells, width, continues) = expected_shape(index as u64, 0);
        assert_eq!(
            (
                shape.cells(),
                shape.has_unit(),
                shape.width(),
                shape.continues()
            ),
            (cells, false, width, continues),
            "source geometry line {index}"
        );
    }
    assert_eq!(let_go(&mut store, reserve), WindowOutcome::Applied);
    assert!(store.cache.resident(made).is_none());
    let job = store.take_read_job(reserve).expect("the released read job");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the original sections verify");
    assert_eq!(store.finish_read(done), Finished::Installed);

    let (body_ptr, shapes_ptr) = {
        let (bytes, shapes) = store.cache.resident(made).expect("the protected pair");
        assert_eq!(shapes, expected.as_slice());
        (bytes.as_ptr(), shapes.as_ptr())
    };
    for other in 1000..1004 {
        let job = PackJob {
            key: (0, other),
            body: Arc::from(format!("other body {other}").into_bytes()),
        };
        let packed = pack(&job);
        let _ = store.cache.take(other, Source::Packed(&packed.bytes));
    }
    let (bytes, shapes) = store
        .cache
        .resident(made)
        .expect("the protected pair survives four ordinary fills");
    assert_eq!(
        bytes.as_ptr(),
        body_ptr,
        "the protected body stays in place"
    );
    assert_eq!(
        shapes.as_ptr(),
        shapes_ptr,
        "the protected shapes stay in place"
    );
    assert_eq!(shapes, expected.as_slice());
    store.check().expect("the store stays valid");
}

#[test]
fn a_fragment_indexes_protected_shapes_by_the_original_record() {
    let reserve = Reserve {
        session: 211,
        generation: 212,
        id: 213,
    };
    let (mut store, sections) =
        accepted_store_sections(8, |number| shaped_line(number, 0), reserve);
    store.set_aside(256);
    for number in 10..=20 {
        let rows = if number == 15 {
            vec![row_of(999)]
        } else {
            vec![shaped_row(number, 0)]
        };
        store.push(&rows, 256 + number, Some(1));
    }
    assert_eq!(
        store.close_frame(10),
        Closed::Matched {
            next: 256,
            changed: vec![LineNo(15)],
        }
    );
    assert_eq!(store.blocks.len(), 3, "two fragments and one plain line");
    let made = store.blocks[0].made;
    assert_eq!(store.blocks[2].made, made);
    let fragment_shapes: Vec<(usize, Shape)> = store
        .blocks
        .iter()
        .filter(|block| recorded_of(block).is_some())
        .flat_map(|block| (block.front..block.end).map(|index| (index, block.shape(index))))
        .collect();
    assert!(!fragment_shapes.is_empty(), "the fragments hold lines");

    assert_eq!(let_go(&mut store, reserve), WindowOutcome::Applied);
    let job = store.take_read_job(reserve).expect("the fragment read job");
    let done = load(job, &sections.prefix, &sections.geometry, &sections.body)
        .expect("the original sections verify");
    assert_eq!(store.finish_read(done), Finished::Installed);
    let (_, shapes) = store.cache.resident(made).expect("the protected pair");
    assert_eq!(shapes.len(), 256, "the original record's shapes are kept");
    for (index, shape) in fragment_shapes {
        assert_eq!(
            shapes[index], shape,
            "fragment line {index} is indexed in the original record"
        );
    }
    let (cells, width, continues) = expected_shape(10, 0);
    assert_eq!(
        (
            shapes[10].cells(),
            shapes[10].has_unit(),
            shapes[10].width(),
            shapes[10].continues()
        ),
        (cells, false, width, continues)
    );
    assert_ne!(
        shapes[0], shapes[10],
        "the fragment does not start its shapes at zero"
    );
    store.check().expect("the fragmented store stays valid");
}

pub(in crate::lines::store) fn shaped_pair_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 8);
    for number in 0..512 {
        let variant = if number < 256 { 0 } else { 1 };
        let rows = vec![shaped_row(number, variant)];
        store.push(&rows, number, Some(1));
    }
    store
}

pub(in crate::lines::store) fn pair_store(
    reserve_a: Reserve,
    reserve_b: Reserve,
) -> (LineStore, Sections, Sections) {
    let mut store = shaped_pair_store();
    pack_all(&mut store);
    assert_eq!(store.blocks.len(), 2);
    let sections_a = accept_record(&mut store, reserve_a);
    let sections_b = accept_record(&mut store, reserve_b);
    (store, sections_a, sections_b)
}

#[test]
fn stale_response_and_reprotected_record_keep_each_pair_whole() {
    let reserve_a = Reserve {
        session: 221,
        generation: 222,
        id: 223,
    };
    let reserve_b = Reserve {
        session: 221,
        generation: 222,
        id: 224,
    };
    let (mut store, sections_a, sections_b) = pair_store(reserve_a, reserve_b);
    let made_a = store.blocks[0].made;
    let made_b = store.blocks[1].made;
    let expected_a: Vec<Shape> = (0..256).map(|index| store.blocks[0].shape(index)).collect();
    let expected_b: Vec<Shape> = (0..256).map(|index| store.blocks[1].shape(index)).collect();
    assert_ne!(
        expected_a[0], expected_b[0],
        "the records have different shapes"
    );

    assert_eq!(let_go(&mut store, reserve_a), WindowOutcome::Applied);
    let job = store.take_read_job(reserve_a).expect("record A read job");
    let done = load(
        job,
        &sections_a.prefix,
        &sections_a.geometry,
        &sections_a.body,
    )
    .expect("record A verifies");
    assert_eq!(store.finish_read(done), Finished::Installed);
    let (body_a_ptr, shapes_a_ptr) = {
        let (bytes, shapes) = store.cache.resident(made_a).expect("record A protected");
        assert_eq!(shapes, expected_a.as_slice());
        (bytes.as_ptr(), shapes.as_ptr())
    };

    let stale_job = store.take_read_job(reserve_b).expect("record B read job");
    let stale_done = load(
        stale_job,
        &sections_b.prefix,
        &sections_b.geometry,
        &sections_b.body,
    )
    .expect("record B verifies");
    assert!(store.cancel_read(stale_job));
    assert_eq!(store.finish_read(stale_done), Finished::Stale);
    let (bytes, shapes) = store
        .cache
        .resident(made_a)
        .expect("record A stays protected");
    assert_eq!(bytes.as_ptr(), body_a_ptr);
    assert_eq!(shapes.as_ptr(), shapes_a_ptr);
    assert_eq!(shapes, expected_a.as_slice());
    assert!(store.cache.resident(made_b).is_none());

    assert_eq!(let_go(&mut store, reserve_b), WindowOutcome::Applied);
    let job = store.take_read_job(reserve_b).expect("record B read job");
    let done = load(
        job,
        &sections_b.prefix,
        &sections_b.geometry,
        &sections_b.body,
    )
    .expect("record B verifies");
    assert_eq!(store.finish_read(done), Finished::Installed);
    // A is ordinary now, its pair whole while its body stays: no other
    // body came in to make it leave.
    let (bytes, shapes) = store
        .cache
        .resident(made_a)
        .expect("record A keeps its pair");
    assert_eq!(bytes.as_ptr(), body_a_ptr);
    assert_eq!(shapes.as_ptr(), shapes_a_ptr);
    assert_eq!(shapes, expected_a.as_slice());
    let (bytes, shapes) = store.cache.resident(made_b).expect("record B protected");
    assert_eq!(shapes, expected_b.as_slice());
    let body_b_ptr = bytes.as_ptr();
    let shapes_b_ptr = shapes.as_ptr();
    assert_eq!(
        store.cache.get(made_b).map(|bytes| bytes.as_ptr()),
        Some(body_b_ptr)
    );

    store.cache.forget(made_a);
    assert!(store.cache.resident(made_a).is_none(), "forget takes A's pair");
    assert!(store.cache.get(made_a).is_none(), "and its body");
    let (bytes, shapes) = store
        .cache
        .resident(made_b)
        .expect("record B stays protected");
    assert_eq!(bytes.as_ptr(), body_b_ptr);
    assert_eq!(shapes.as_ptr(), shapes_b_ptr);
    assert_eq!(shapes, expected_b.as_slice());
    store.cache.forget(made_b);
    assert!(store.cache.resident(made_a).is_none());
    assert!(store.cache.resident(made_b).is_none());
    store
        .cache
        .admit(made_b, b"ordinary body".to_vec().into_boxed_slice());
    assert!(store.cache.get(made_b).is_some());
    assert!(
        store.cache.resident(made_b).is_none(),
        "forget clears the protected pair, not just its body"
    );
    store.check().expect("the two-record store stays valid");
}
