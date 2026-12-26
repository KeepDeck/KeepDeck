use std::ops::ControlFlow;

use crate::lines::block::tests::{closed_bytes, packed_bytes, plain_headers};
use crate::lines::block::Block;
use crate::lines::tests::{assert_restored, printed};
use crate::lines::{pack, LineStore, Toward};
use crate::record::{
    check_parts_limit, read_body, read_geometry, read_prefix, record_parts, GeometryLine,
};
use crate::Row;

const WIDTH: usize = 7;
const ID: u64 = 37;
const RICH: &str = "\x1b[31mhello\x1b[0m \x1b[44m\x1b[3Xok\t中文\u{2764}\u{fe0f}e\u{301}\x1b]8;;u\x1b\\link\x1b]8;;\x1b\\ end";

fn filler(number: u64) -> Vec<Row> {
    printed(format!("n{number:04}").as_bytes(), WIDTH, 7)
}

fn rich_line() -> Vec<Row> {
    printed(RICH.as_bytes(), WIDTH, 80)
}

fn check_block_record(block: &Block, id: u64, raw: &[u8], rows: &[Vec<Row>]) {
    let geometry_lines: Vec<GeometryLine> = plain_headers(block)
        .expect("plain headers")
        .iter()
        .map(GeometryLine::from)
        .collect();
    let body = packed_bytes(block).expect("expected a packed block");
    let parts = record_parts(id, block.base, &geometry_lines, body).expect("parts");
    assert_eq!(parts.body().as_ptr(), body.as_ptr());
    assert_eq!(parts.descriptor().id, id);
    assert_eq!(parts.descriptor().base, block.base);
    assert_eq!(
        parts.descriptor().lines,
        u16::try_from(block.len()).expect("line count")
    );
    assert_eq!(
        usize::try_from(parts.descriptor().raw_len).expect("raw length"),
        raw.len()
    );
    let prefix = read_prefix(parts.prefix(), parts.descriptor()).expect("prefix");
    let geometry = read_geometry(parts.geometry(), &prefix).expect("geometry");
    assert_eq!(geometry.lines(), geometry_lines.as_slice());
    let loaded = read_body(parts.body(), &geometry).expect("loaded");
    assert_eq!(loaded.id(), id);
    assert_eq!(loaded.base(), block.base);
    assert_eq!(loaded.as_bytes(), raw);
    assert_eq!(geometry.lines().len(), block.len());
    for (index, header) in plain_headers(block)
        .expect("plain headers")
        .iter()
        .enumerate()
    {
        assert_restored(&rows[index], loaded.as_bytes(), index, header);
    }
}

fn accessible(store: &mut LineStore, width: usize) -> (Vec<(u64, String)>, Vec<Row>) {
    let mut texts = Vec::new();
    let _ = store.scan(0, Toward::Newer, &mut |line, text| {
        texts.push((line.0, text.text().to_string()));
        ControlFlow::Continue(())
    });
    let (mut rows, mut starts) = (Vec::new(), Vec::new());
    let mut walk = store.rows_from(0, width).expect("the body is available");
    while walk
        .next_line(&mut rows, &mut starts)
        .expect("the body is available")
        .is_some()
    {}
    (texts, rows)
}

#[test]
fn packed_block_records_full_body_through_trimmed_window() {
    let rich = rich_line();
    assert!(rich.len() > 1, "the rich line wraps");

    let mut store = LineStore::new(usize::MAX, WIDTH);
    for number in 0..256 {
        store.push(&filler(number), number, None);
    }
    let mut selected_rows = Vec::with_capacity(256);
    for index in 0..256 {
        let rows = if index == 1 {
            rich.clone()
        } else {
            filler(256 + index as u64)
        };
        store.push(&rows, 256 + index as u64, None);
        selected_rows.push(rows);
    }
    assert_eq!(store.blocks.len(), 2, "two real blocks");
    assert_eq!(store.blocks[0].base, 0);
    assert_eq!(store.blocks[1].base, 256);
    assert_eq!(store.blocks[1].len(), 256);
    assert_ne!(store.blocks[1].arrival(1), store.blocks[1].arrival(0));
    let neighbor_raw = closed_bytes(&store.blocks[0]).expect("the first block closed");
    let saved_base = store.blocks[1].base;
    let saved_headers = plain_headers(&store.blocks[1])
        .expect("plain headers")
        .to_vec();
    let saved_raw = closed_bytes(&store.blocks[1]).expect("the selected block closed");
    assert_ne!(neighbor_raw, saved_raw);
    let saved_raw = saved_raw.to_vec();

    while let Some(job) = store.take_pack_job() {
        store.install(pack(&job));
    }
    assert!(
        store
            .blocks
            .iter()
            .all(|block| packed_bytes(block).is_some()),
        "both closed blocks packed"
    );
    let packed_ptr = packed_bytes(&store.blocks[1])
        .expect("the block is packed")
        .as_ptr();
    let packed_before = packed_bytes(&store.blocks[1])
        .expect("the block is packed")
        .to_vec();
    assert_eq!(store.blocks[1].base, saved_base);
    assert_eq!(
        plain_headers(&store.blocks[1]).expect("plain headers"),
        saved_headers.as_slice()
    );

    check_block_record(&store.blocks[1], ID, &saved_raw, &selected_rows);
    assert_eq!(store.blocks.len(), 2);
    assert_eq!(store.blocks[0].base, 0, "the neighbor stays held");

    let pulled = store.pull().expect("a line is taken back");
    assert_eq!(pulled.number, saved_base + 255);
    assert_eq!(
        packed_bytes(&store.blocks[1])
            .expect("the block is packed")
            .as_ptr(),
        packed_ptr
    );
    assert_eq!(store.blocks[1].front, 0);
    assert_eq!(store.blocks[1].end, 255);

    let kept_arrival: u64 = (1..255)
        .map(|index| u64::from(store.blocks[1].arrival(index)))
        .sum();
    store.set_limit(usize::try_from(kept_arrival).expect("arrival limit"));
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks.len(), 1);
    let trimmed = &store.blocks[0];
    assert_eq!(trimmed.base, saved_base);
    assert_eq!(trimmed.front, 1);
    assert_eq!(trimmed.end, 255);
    assert_eq!(trimmed.len(), 256);
    assert!(packed_bytes(trimmed).is_some());
    let trimmed_bytes = packed_bytes(trimmed).expect("the block is packed");
    assert_eq!(trimmed_bytes.as_ptr(), packed_ptr);
    assert_eq!(trimmed_bytes, packed_before.as_slice());
    assert_eq!(
        plain_headers(trimmed).expect("plain headers"),
        saved_headers.as_slice()
    );
    assert_eq!(store.lines(), 254);
    assert_eq!(store.first(), Some(saved_base + 1));
    assert!(!store.holds(saved_base));
    assert!(!store.holds(saved_base + 255));
    assert!(store.holds(saved_base + 1));
    assert!(store.holds(saved_base + 254));
    store.check().expect("trimmed store invariants");

    let visible_before = accessible(&mut store, WIDTH);
    assert_eq!(visible_before.0.len(), 254);
    assert_eq!(
        visible_before
            .0
            .iter()
            .map(|(line, _)| *line)
            .collect::<Vec<_>>(),
        (saved_base + 1..=saved_base + 254).collect::<Vec<_>>()
    );
    assert_eq!(
        visible_before.1.len(),
        selected_rows[1..255].iter().map(Vec::len).sum::<usize>(),
        "kept rows"
    );
    for (visible, kept) in visible_before
        .1
        .iter()
        .zip(selected_rows[1..255].iter().flatten())
    {
        assert_eq!(visible.cells(), kept.cells());
        assert_eq!(visible.wrapped(), kept.wrapped());
    }
    assert_eq!(
        store.rows_at(WIDTH).expect("the body is available"),
        visible_before.1.len() as u64
    );
    check_block_record(&store.blocks[0], ID, &saved_raw, &selected_rows);
    let visible_after_read = accessible(&mut store, WIDTH);
    assert_eq!(visible_after_read, visible_before);

    let geometry_lines: Vec<GeometryLine> = saved_headers.iter().map(GeometryLine::from).collect();
    let raw_len = u32::try_from(saved_raw.len()).expect("raw length");
    {
        let body = packed_bytes(&store.blocks[0]).expect("the block is packed");
        let parts = check_parts_limit(ID, saved_base, &geometry_lines, body, raw_len);
        assert_eq!(parts.body().as_ptr(), packed_ptr);
        assert_eq!(parts.descriptor().base, saved_base);
        assert_eq!(parts.descriptor().lines, 256);
    }
    let block = &store.blocks[0];
    assert_eq!(block.front, 1);
    assert_eq!(block.end, 255);
    assert_eq!(
        plain_headers(block).expect("plain headers"),
        saved_headers.as_slice()
    );
    let block_bytes = packed_bytes(block).expect("the block is packed");
    assert_eq!(block_bytes.as_ptr(), packed_ptr);
    assert_eq!(block_bytes, packed_before.as_slice());
    check_block_record(&store.blocks[0], ID, &saved_raw, &selected_rows);
    assert_eq!(accessible(&mut store, WIDTH), visible_before);
    store.check().expect("store still valid after refusal");
}
