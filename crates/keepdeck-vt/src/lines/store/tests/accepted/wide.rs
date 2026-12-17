use std::sync::Arc;

use super::super::{assert_same_rows_from, cached, scanned};
use super::confirm_record;
use crate::lines::block::tests::{
    held_lines_ptr, packed_bytes, packed_owner, plain_headers, recorded_of,
};
use crate::lines::pack::{pack, Packed};
use crate::lines::tests::printed;
use crate::lines::LineStore;
use crate::Row;

fn wide_line(number: u64) -> Vec<Row> {
    let rows = printed(format!("{number:02x}中").as_bytes(), 4, 20);
    assert_eq!(rows.len(), 1, "line {number}");
    let cells = rows[0].cells();
    assert_eq!(cells.len(), 4, "line {number}");
    assert!(cells[2].is_wide(), "line {number}");
    assert!(cells[3].is_spacer(), "line {number}");
    rows
}

fn wide_store() -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    for number in 0..=255 {
        store.push(&wide_line(number), number, None);
    }
    let headers = plain_headers(&store.blocks[0]).expect("plain headers");
    assert_eq!(headers.len(), 256);
    for header in headers {
        let shape = header.shape();
        assert_eq!(shape.cells(), 4);
        assert_eq!(shape.width(), 4);
        assert!(shape.has_unit());
    }
    store
}

fn assert_same_wide(
    plain: &mut LineStore,
    accepted: &mut LineStore,
    width: usize,
    expected: &[(u64, String)],
) {
    assert_eq!(
        plain.rows_at(width).expect("the body is available"),
        accepted.rows_at(width).expect("the body is available")
    );
    for line in 0..=255_u64 {
        for sub in 0..=2 {
            assert_eq!(
                plain
                    .index_of(line, sub, width)
                    .expect("the body is available"),
                accepted
                    .index_of(line, sub, width)
                    .expect("the body is available"),
                "index_of line {line} row {sub} at width {width}"
            );
        }
    }
    assert_same_rows_from(plain, accepted, width);
    assert_eq!(scanned(plain), expected);
    assert_eq!(scanned(accepted), expected);
}

fn assert_accepted_storage(
    store: &LineStore,
    bytes_at: *const u8,
    owner_at: *const Packed,
    lines_at: *const u8,
) {
    let block = &store.blocks[0];
    assert!(recorded_of(block).is_some());
    assert_eq!(
        packed_bytes(block).expect("packed bytes").as_ptr(),
        bytes_at
    );
    assert_eq!(
        Arc::as_ptr(packed_owner(block).expect("packed owner")),
        owner_at
    );
    assert_eq!(held_lines_ptr(block).expect("held lines"), lines_at);
    store.check().expect("the store invariants hold");
}

#[test]
fn confirmed_wide_block_keeps_allocations_and_reflows_without_ascii_only_text() {
    let mut plain = wide_store();
    let mut accepted = wide_store();
    let expected: Vec<(u64, String)> = (0..=255_u64)
        .map(|number| (number, format!("{number:02x}中")))
        .collect();

    let job = accepted
        .take_pack_job()
        .expect("the closed wide block is packed");
    let packed = pack(&job);
    let bytes_at = packed.bytes.as_ptr();
    accepted.install(packed);
    let owner_at = Arc::as_ptr(packed_owner(&accepted.blocks[0]).expect("packed owner"));
    assert_eq!(
        packed_bytes(&accepted.blocks[0])
            .expect("packed bytes")
            .as_ptr(),
        bytes_at
    );
    assert!(!cached(&accepted), "install leaves the cache empty");
    confirm_record(&mut accepted);
    assert!(recorded_of(&plain.blocks[0]).is_none());
    assert!(recorded_of(&accepted.blocks[0]).is_some());
    assert!(!cached(&accepted), "acceptance leaves the cache empty");
    let lines_at = held_lines_ptr(&accepted.blocks[0]).expect("held lines");
    assert_accepted_storage(&accepted, bytes_at, owner_at, lines_at);
    plain.check().expect("the plain store is valid");

    plain.set_width(3).expect("the body is available");
    accepted.set_width(3).expect("the body is available");
    assert!(
        cached(&accepted),
        "width 3 recount fills the cache before scan"
    );
    assert_accepted_storage(&accepted, bytes_at, owner_at, lines_at);
    plain.check().expect("the plain store is valid at width 3");
    assert_same_wide(&mut plain, &mut accepted, 3, &expected);

    plain.set_width(4).expect("the body is available");
    accepted.set_width(4).expect("the body is available");
    assert_accepted_storage(&accepted, bytes_at, owner_at, lines_at);
    plain.check().expect("the plain store is valid at width 4");
    assert_same_wide(&mut plain, &mut accepted, 4, &expected);

    plain.count(5).expect("the body is available");
    accepted.count(5).expect("the body is available");
    assert_accepted_storage(&accepted, bytes_at, owner_at, lines_at);
    plain
        .check()
        .expect("the plain store is valid after count 5");
    assert_same_wide(&mut plain, &mut accepted, 5, &expected);
    assert_same_wide(&mut plain, &mut accepted, 3, &expected);
}
