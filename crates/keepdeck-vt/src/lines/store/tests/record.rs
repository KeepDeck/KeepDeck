use std::ops::ControlFlow;

use crate::lines::block::{Block, Body};
use crate::lines::tests::{assert_restored, printed};
use crate::lines::{pack, LineStore, Toward};
use crate::record::{
    check_parts_limit, read_body, read_geometry, read_prefix, record_parts, GeometryLine,
    PREFIX_LEN,
};
use crate::{Cell, Row};

const WIDTH: usize = 7;
const ID: u64 = 37;
const RICH: &str = "\x1b[31mhello\x1b[0m \x1b[44m\x1b[3Xok\t中文\u{2764}\u{fe0f}e\u{301}\x1b]8;;u\x1b\\link\x1b]8;;\x1b\\ end";

fn filler(number: u64) -> Vec<Row> {
    printed(format!("n{number:04}").as_bytes(), WIDTH, 7)
}

fn rich_line() -> Vec<Row> {
    printed(RICH.as_bytes(), WIDTH, 80)
}

fn compose(prefix: &[u8], geometry: &[u8], packed: &[u8]) -> Vec<u8> {
    let mut file = Vec::with_capacity(prefix.len() + geometry.len() + packed.len());
    file.extend_from_slice(prefix);
    file.extend_from_slice(geometry);
    file.extend_from_slice(packed);
    file
}

fn packed_body(block: &Block) -> &[u8] {
    match &block.body {
        Body::Packed(bytes) => bytes.as_ref(),
        _ => panic!("expected a packed block"),
    }
}

fn check_block_record(block: &Block, id: u64, raw: &[u8], rows: &[Vec<Row>]) {
    let geometry_lines: Vec<GeometryLine> = block.headers.iter().map(GeometryLine::from).collect();
    let body = packed_body(block);
    let parts = record_parts(id, block.base, &geometry_lines, body).expect("parts");
    assert_eq!(parts.body().as_ptr(), body.as_ptr());
    assert_eq!(parts.descriptor().id, id);
    assert_eq!(parts.descriptor().base, block.base);
    assert_eq!(
        parts.descriptor().lines,
        u16::try_from(block.headers.len()).expect("line count")
    );
    assert_eq!(
        usize::try_from(parts.descriptor().raw_len).expect("raw length"),
        raw.len()
    );
    let file = compose(parts.prefix(), parts.geometry(), parts.body());
    let prefix = read_prefix(&file, parts.descriptor()).expect("prefix");
    let geometry_end = PREFIX_LEN + usize::from(prefix.geom_len);
    let geometry = read_geometry(&file[PREFIX_LEN..geometry_end], &prefix).expect("geometry");
    let loaded = read_body(&file[geometry_end..], &geometry).expect("loaded");
    assert_eq!(loaded.id(), id);
    assert_eq!(loaded.base(), block.base);
    assert_eq!(loaded.as_bytes(), raw);
    assert_eq!(geometry.lines().len(), block.headers.len());
    for (index, header) in block.headers.iter().enumerate() {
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
    let mut walk = store.rows_from(0, width);
    while walk.next_line(&mut rows, &mut starts).is_some() {}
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
    assert_eq!(store.blocks[1].headers.len(), 256);
    let neighbor_raw = match &store.blocks[0].body {
        Body::Closed(bytes) => bytes.to_vec(),
        _ => panic!("the first block closed"),
    };
    let saved_base = store.blocks[1].base;
    let saved_headers = store.blocks[1].headers.clone();
    let saved_raw = match &store.blocks[1].body {
        Body::Closed(bytes) => bytes.to_vec(),
        _ => panic!("the selected block closed"),
    };
    assert_ne!(neighbor_raw, saved_raw);

    while let Some(job) = store.take_pack_job() {
        store.install(pack(&job));
    }
    assert!(
        store
            .blocks
            .iter()
            .all(|block| matches!(block.body, Body::Packed(_))),
        "both closed blocks packed"
    );
    let packed_ptr = packed_body(&store.blocks[1]).as_ptr();
    let packed_before = packed_body(&store.blocks[1]).to_vec();
    assert_eq!(store.blocks[1].base, saved_base);
    assert_eq!(store.blocks[1].headers, saved_headers);

    check_block_record(&store.blocks[1], ID, &saved_raw, &selected_rows);
    assert_eq!(store.blocks.len(), 2);
    assert_eq!(store.blocks[0].base, 0, "the neighbor stays held");

    let pulled = store.pull().expect("a line is taken back");
    assert_eq!(pulled.number, saved_base + 255);
    assert_eq!(packed_body(&store.blocks[1]).as_ptr(), packed_ptr);
    assert_eq!(store.blocks[1].front, 0);
    assert_eq!(store.blocks[1].end, 255);

    let kept_arrival: u64 = saved_headers[1..255]
        .iter()
        .map(|header| u64::from(header.arrival))
        .sum();
    store.set_limit(usize::try_from(kept_arrival).expect("arrival limit"));
    assert_eq!(store.fit(0), 0);
    assert_eq!(store.blocks.len(), 1);
    let trimmed = &store.blocks[0];
    assert_eq!(trimmed.base, saved_base);
    assert_eq!(trimmed.front, 1);
    assert_eq!(trimmed.end, 255);
    assert_eq!(trimmed.headers.len(), 256);
    assert!(matches!(trimmed.body, Body::Packed(_)));
    assert_eq!(packed_body(trimmed).as_ptr(), packed_ptr);
    assert_eq!(packed_body(trimmed), packed_before.as_slice());
    assert_eq!(trimmed.headers, saved_headers);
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
    let kept_rows: Vec<(Vec<Cell>, bool)> = selected_rows[1..255]
        .iter()
        .flatten()
        .map(|row| (row.cells().to_vec(), row.wrapped()))
        .collect();
    let visible_rows: Vec<(Vec<Cell>, bool)> = visible_before
        .1
        .iter()
        .map(|row| (row.cells().to_vec(), row.wrapped()))
        .collect();
    assert_eq!(visible_rows, kept_rows);
    assert_eq!(store.rows_at(WIDTH), visible_before.1.len() as u64);
    check_block_record(&store.blocks[0], ID, &saved_raw, &selected_rows);
    let visible_after_read = accessible(&mut store, WIDTH);
    assert_eq!(visible_after_read, visible_before);

    let geometry_lines: Vec<GeometryLine> = saved_headers.iter().map(GeometryLine::from).collect();
    let raw_len = u32::try_from(saved_raw.len()).expect("raw length");
    {
        let body = packed_body(&store.blocks[0]);
        let parts = check_parts_limit(ID, saved_base, &geometry_lines, body, raw_len);
        assert_eq!(parts.body().as_ptr(), packed_ptr);
        assert_eq!(parts.descriptor().base, saved_base);
        assert_eq!(parts.descriptor().lines, 256);
    }
    let block = &store.blocks[0];
    assert_eq!(block.front, 1);
    assert_eq!(block.end, 255);
    assert_eq!(block.headers, saved_headers);
    assert_eq!(packed_body(block).as_ptr(), packed_ptr);
    assert_eq!(packed_body(block), packed_before.as_slice());
    check_block_record(&store.blocks[0], ID, &saved_raw, &selected_rows);
    assert_eq!(accessible(&mut store, WIDTH), visible_before);
    store.check().expect("store still valid after refusal");
}
