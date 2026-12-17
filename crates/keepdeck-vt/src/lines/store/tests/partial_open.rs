use super::{line_texts, scanned};
use crate::lines::pack::Source;
use crate::lines::tests::printed;
use crate::lines::LineStore;

#[derive(Debug, PartialEq, Eq)]
struct BytesState {
    ptr: usize,
    len: usize,
    crc: u32,
}

#[derive(Debug, PartialEq, Eq)]
struct PaletteState {
    offsets: BytesState,
    bytes: BytesState,
    style: Option<(usize, u32)>,
}

fn bytes_state(bytes: &[u8]) -> BytesState {
    BytesState {
        ptr: bytes.as_ptr() as usize,
        len: bytes.len(),
        crc: crc32fast::hash(bytes),
    }
}

fn palette_snapshot(store: &LineStore) -> PaletteState {
    let Source::Builder(builder) = store.blocks[0].source() else {
        panic!("an open block");
    };
    let palette = builder.view().palette();
    PaletteState {
        offsets: bytes_state(palette.offsets),
        bytes: bytes_state(palette.bytes),
        style: palette
            .style(0)
            .map(|style| (style.len(), crc32fast::hash(style))),
    }
}

#[test]
fn open_split_after_eviction_keeps_one_line_and_next_push_stays_in_the_block() {
    let gone = printed(b"old0", 4, 20);
    let long = printed(b"abcdefghij", 4, 20);
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&gone, 0, Some(1));
    store.push(&long, 1, Some(5));
    let made = store.blocks[0].made;
    store.set_limit(5);
    assert_eq!(store.fit(0), 0);
    assert_eq!((store.blocks[0].front, store.blocks[0].end), (1, 2));
    assert_eq!(store.lines(), 1);
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 5);
    assert_eq!(store.first(), Some(1));
    assert_eq!(
        scanned(&mut store),
        [(1, "abcdefghij".to_string())],
        "the evicted line is no longer searched"
    );
    let builder_ptr = match store.blocks[0].source() {
        Source::Builder(builder) => builder as *const _ as usize,
        _ => panic!("an open block"),
    };

    let tail = store.split_last(1).expect("a valid open item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, made);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (1, 2));
    assert_eq!(block.number(1), 1);
    assert_eq!(
        match block.source() {
            Source::Builder(builder) => builder as *const _ as usize,
            _ => panic!("an open block"),
        },
        builder_ptr,
        "the split keeps the same builder"
    );
    assert_eq!(block.shape(1).cells(), 8);
    assert_eq!(block.rows(1), 2);
    assert_eq!(block.arrival(1), 2);
    assert_eq!(store.rows_at(4), 2);
    assert_eq!(store.arrival(), 2);
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), 2);
    assert_eq!(store.first(), Some(1));
    assert!(!store.holds(0));
    assert!(store.holds(1));
    assert_eq!(scanned(&mut store), [(1, "abcdefgh".to_string())]);
    store.check().expect("the split open store is valid");

    let next = printed(b"next", 4, 20);
    store.push(&next, 2, Some(1));
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, made);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (1, 3));
    assert_eq!(block.number(1), 1);
    assert_eq!(block.number(2), 2);
    assert_eq!(
        match block.source() {
            Source::Builder(builder) => builder as *const _ as usize,
            _ => panic!("an open block"),
        },
        builder_ptr,
        "the next line is pushed into the same builder"
    );
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 3);
    assert_eq!(store.lines(), 2);
    assert_eq!(store.high(), 3);
    assert_eq!(store.first(), Some(1));
    assert_eq!(
        scanned(&mut store),
        [(1, "abcdefgh".to_string()), (2, "next".to_string())]
    );
    store
        .check()
        .expect("the next open line is in the same block");
}

#[test]
fn open_split_preserves_the_remaining_neighbor_before_the_tail() {
    let gone = printed(b"old0", 4, 20);
    let neighbor = printed(b"prev", 4, 20);
    let long = printed(b"abcdefghij", 4, 20);
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&gone, 0, Some(1));
    store.push(&neighbor, 1, Some(2));
    store.push(&long, 2, Some(5));
    let made = store.blocks[0].made;
    store.set_limit(7);
    assert_eq!(store.fit(0), 0);
    assert_eq!((store.blocks[0].front, store.blocks[0].end), (1, 3));
    assert_eq!(store.lines(), 2);
    assert_eq!(store.rows_at(4), 4);
    assert_eq!(store.arrival(), 7);
    assert_eq!(store.first(), Some(1));
    assert_eq!(
        line_texts(&store, 4),
        [(1, "prev".to_string()), (2, "abcdefghij".to_string())]
    );
    let before_hash = store.blocks[0].hash(1);
    let before_bytes = {
        let Source::Builder(builder) = store.blocks[0].source() else {
            panic!("an open block");
        };
        let view = builder.view();
        let line = view.line(1);
        (
            line.text.to_string(),
            line.runs.to_vec(),
            line.layout.to_vec(),
        )
    };

    let tail = store.split_last(1).expect("a valid open item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (3, 1, None));
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, made);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (1, 3));
    assert_eq!(block.number(1), 1);
    assert_eq!(block.number(2), 2);
    assert_eq!(block.shape(1).cells(), 4);
    assert_eq!(block.shape(2).cells(), 8);
    assert_eq!(block.rows(1), 1);
    assert_eq!(block.arrival(1), 2);
    assert_eq!(block.rows(2), 2);
    assert_eq!(block.arrival(2), 2);
    assert_eq!(block.hash(1), before_hash, "the neighbor hash is unchanged");
    assert_eq!(
        line_texts(&store, 4),
        [(1, "prev".to_string()), (2, "abcdefgh".to_string())]
    );
    assert_eq!(
        scanned(&mut store),
        [(1, "prev".to_string()), (2, "abcdefgh".to_string())],
        "the evicted line is absent from search"
    );
    let after_bytes = {
        let Source::Builder(builder) = store.blocks[0].source() else {
            panic!("an open block");
        };
        let view = builder.view();
        let line = view.line(1);
        (
            line.text.to_string(),
            line.runs.to_vec(),
            line.layout.to_vec(),
        )
    };
    assert_eq!(
        after_bytes, before_bytes,
        "the neighbor byte range is unchanged"
    );
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 4);
    assert_eq!(store.lines(), 2);
    assert_eq!(store.high(), 3);
    assert_eq!(store.first(), Some(1));
    assert!(!store.holds(0));
    assert!(store.holds(1));
    assert!(store.holds(2));
    store.check().expect("the split store keeps its neighbor");
}

#[test]
fn open_split_keeps_a_link_style_crossing_the_cut_without_new_palette_entries() {
    let link = format!("https://example.test/{}", "long-segment/".repeat(32));
    let input = format!("\x1b]8;;{link}\x1b\\abcdefghij\x1b]8;;\x1b\\");
    let rows = printed(input.as_bytes(), 4, 20);
    assert_eq!(rows.len(), 3);
    assert!(rows
        .iter()
        .flat_map(|row| row.cells())
        .any(|cell| cell.hyperlink() == Some(link.as_str())));
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&rows, 0, Some(5));
    let before_palette = palette_snapshot(&store);
    assert!(before_palette.style.is_some());
    {
        let Source::Builder(builder) = store.blocks[0].source() else {
            panic!("an open block");
        };
        let line = builder.view().line(0);
        assert_eq!(line.text, "abcdefghij");
        assert_eq!(line.runs, [0, 10, 0], "the link style crosses k = 8");
    }

    let tail = store.split_last(1).expect("a valid open item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (1, 1, None));
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, 0);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (0, 1));
    assert_eq!(block.shape(0).cells(), 8);
    assert_eq!(block.rows(0), 2);
    assert_eq!(block.arrival(0), 2);
    assert_eq!(store.rows_at(4), 2);
    assert_eq!(store.arrival(), 2);
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), 1);
    assert_eq!(
        palette_snapshot(&store),
        before_palette,
        "the link style, palette bytes and offsets stay unchanged"
    );
    let head = {
        let Source::Builder(builder) = store.blocks[0].source() else {
            panic!("an open block");
        };
        let view = builder.view();
        let line = view.line(0);
        (line.text.to_string(), line.runs.to_vec())
    };
    assert_eq!(head.0, "abcdefgh");
    assert_eq!(head.1, [0, 8, 0], "the head uses the existing style id");
    let mut head_rows = Vec::new();
    let mut starts = Vec::new();
    assert_eq!(
        store.rows_from(0, 4).next_line(&mut head_rows, &mut starts),
        Some((0, 0))
    );
    assert_eq!(head_rows.len(), 2);
    assert!(head_rows
        .iter()
        .flat_map(|row| row.cells())
        .filter(|cell| cell.has_content())
        .all(|cell| cell.hyperlink() == Some(link.as_str())));
    assert_eq!(scanned(&mut store), [(0, "abcdefgh".to_string())]);
    store.check().expect("the split linked open store is valid");
}

#[test]
fn open_split_refuses_a_boundary_inside_a_unit_without_changing_the_block() {
    let rows = printed("a中b".as_bytes(), 6, 20);
    let mut store = LineStore::new(usize::MAX, 1);
    store.push(&rows, 0, Some(1));
    assert_eq!(store.blocks[0].rows(0), 4);
    let before_made = store.blocks[0].made;
    let before_hash = store.blocks[0].hash(0);
    let before_bytes = {
        let Source::Builder(builder) = store.blocks[0].source() else {
            panic!("an open block");
        };
        let view = builder.view();
        let line = view.line(0);
        (
            line.text.to_string(),
            line.runs.to_vec(),
            line.layout.to_vec(),
        )
    };
    assert!(store.split_last(2).is_none());
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, before_made);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (0, 1));
    assert_eq!(block.hash(0), before_hash);
    assert_eq!(block.rows(0), 4);
    assert_eq!(block.arrival(0), 1);
    let after_bytes = {
        let Source::Builder(builder) = store.blocks[0].source() else {
            panic!("an open block");
        };
        let view = builder.view();
        let line = view.line(0);
        (
            line.text.to_string(),
            line.runs.to_vec(),
            line.layout.to_vec(),
        )
    };
    assert_eq!(after_bytes, before_bytes, "the open block is unchanged");
    assert_eq!(store.rows_at(1), 4);
    assert_eq!(store.arrival(), 1);
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), 1);
    assert_eq!(scanned(&mut store), [(0, "a中b".to_string())]);
    store
        .check()
        .expect("the refused open split leaves the block valid");

    let pulled = store.pull().expect("the ordinary whole pull");
    assert_eq!(pulled.number, 0);
    assert_eq!(pulled.rows.len(), 4);
    assert_eq!(pulled.arrival, Some(1));
    assert!(store.blocks.is_empty());
    store.check().expect("the pulled open store is valid");
}
