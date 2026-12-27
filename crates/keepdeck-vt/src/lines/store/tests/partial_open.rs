use super::partial::split_and_seal;
use super::{assert_same_rows, line_bytes, line_texts, scanned};
use crate::lines::block::tests::closed_bytes;
use crate::lines::block::BlockView;
use crate::lines::pack::Source;
use crate::lines::tests::{emulator, feed, printed, texts};
use crate::lines::{LineStore, BLOCK_LINES};
use crate::{Row, TermColor};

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
    let Source::Builder(builder) = store.blocks[0].source().expect("the body is available") else {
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
    assert_eq!(store.rows_at(4).expect("the body is available"), 3);
    assert_eq!(store.arrival(), 5);
    assert_eq!(store.first(), Some(1));
    assert_eq!(
        scanned(&mut store),
        [(1, "abcdefghij".to_string())],
        "the evicted line is no longer searched"
    );
    let builder_ptr = match store.blocks[0].source().expect("the body is available") {
        Source::Builder(builder) => builder as *const _ as usize,
        _ => panic!("an open block"),
    };

    let tail = split_and_seal(&mut store);
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, made);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (1, 2));
    assert_eq!(block.number(1), 1);
    assert_eq!(
        match block.source().expect("the body is available") {
            Source::Builder(builder) => builder as *const _ as usize,
            _ => panic!("an open block"),
        },
        builder_ptr,
        "the split keeps the same builder"
    );
    assert_eq!(block.shape(1).cells(), 8);
    assert_eq!(block.rows(1), 2);
    assert_eq!(block.arrival(1), 2);
    assert_eq!(store.rows_at(4).expect("the body is available"), 2);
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
        match block.source().expect("the body is available") {
            Source::Builder(builder) => builder as *const _ as usize,
            _ => panic!("an open block"),
        },
        builder_ptr,
        "the next line is pushed into the same builder"
    );
    assert_eq!(store.rows_at(4).expect("the body is available"), 3);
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
    assert_eq!(store.rows_at(4).expect("the body is available"), 4);
    assert_eq!(store.arrival(), 7);
    assert_eq!(store.first(), Some(1));
    assert_eq!(
        line_texts(&store, 4),
        [(1, "prev".to_string()), (2, "abcdefghij".to_string())]
    );
    let before_hash = store.blocks[0].hash(1);
    let before_bytes = line_bytes(&store.blocks[0], 1);

    let tail = split_and_seal(&mut store);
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
    let after_bytes = line_bytes(&store.blocks[0], 1);
    assert_eq!(
        after_bytes, before_bytes,
        "the neighbor byte range is unchanged"
    );
    assert_eq!(store.rows_at(4).expect("the body is available"), 3);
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
    let before = line_bytes(&store.blocks[0], 0);
    assert_eq!(before.0, "abcdefghij");
    assert_eq!(before.1, [0, 10, 0], "the link style crosses k = 8");

    let tail = split_and_seal(&mut store);
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (1, 1, None));
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, 0);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (0, 1));
    assert_eq!(block.shape(0).cells(), 8);
    assert_eq!(block.rows(0), 2);
    assert_eq!(block.arrival(0), 2);
    assert_eq!(store.rows_at(4).expect("the body is available"), 2);
    assert_eq!(store.arrival(), 2);
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), 1);
    assert_eq!(
        palette_snapshot(&store),
        before_palette,
        "the link style, palette bytes and offsets stay unchanged"
    );
    let head = line_bytes(&store.blocks[0], 0);
    assert_eq!(head.0, "abcdefgh");
    assert_eq!(head.1, [0, 8, 0], "the head uses the existing style id");
    let mut head_rows = Vec::new();
    let mut starts = Vec::new();
    assert_eq!(
        store
            .rows_from(0, 4)
            .expect("the body is available")
            .next_line(&mut head_rows, &mut starts)
            .expect("the body is available"),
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
    let before_bytes = line_bytes(&store.blocks[0], 0);
    assert!(store.split_last(2).is_none());
    assert_eq!(store.blocks.len(), 1);
    let block = &store.blocks[0];
    assert_eq!(block.made, before_made);
    assert_eq!(block.base, 0);
    assert_eq!((block.front, block.end), (0, 1));
    assert_eq!(block.hash(0), before_hash);
    assert_eq!(block.rows(0), 4);
    assert_eq!(block.arrival(0), 1);
    let after_bytes = line_bytes(&store.blocks[0], 0);
    assert_eq!(after_bytes, before_bytes, "the open block is unchanged");
    assert_eq!(store.rows_at(1).expect("the body is available"), 4);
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

#[test]
fn open_split_preserves_both_cell_colors_in_the_head() {
    let rows = printed(b"\x1b[31mab\x1b[32mcdefghij", 4, 20);
    let red = TermColor::Indexed(1);
    let green = TermColor::Indexed(2);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].cells()[0].fg(), red);
    assert_eq!(rows[0].cells()[1].fg(), red);
    assert_eq!(rows[0].cells()[2].fg(), green);
    assert_eq!(rows[0].cells()[3].fg(), green);
    assert!(rows[1].cells().iter().all(|cell| cell.fg() == green));
    assert_ne!(red, green);

    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&rows, 0, Some(5));
    let tail = split_and_seal(&mut store);
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (1, 1, None));
    let tail_text: String = tail.rows[0]
        .cells()
        .iter()
        .filter(|cell| cell.has_content())
        .map(|cell| cell.base())
        .collect();
    assert_eq!(tail_text, "ij");

    let mut head = Vec::new();
    let mut starts = Vec::new();
    assert_eq!(
        store
            .rows_from(0, 4)
            .expect("the body is available")
            .next_line(&mut head, &mut starts)
            .expect("the body is available"),
        Some((0, 0))
    );
    assert_eq!(head.len(), 2);
    for (row_index, (got_row, want_row)) in head.iter().zip(&rows[..2]).enumerate() {
        assert_eq!(got_row.cells().len(), want_row.cells().len());
        for (col, (got, want)) in got_row.cells().iter().zip(want_row.cells()).enumerate() {
            assert_eq!(
                got, want,
                "head cell row {row_index} col {col} must keep its real cell and color"
            );
            let expected = if row_index == 0 && col < 2 {
                red
            } else {
                green
            };
            assert_eq!(
                got.fg(),
                expected,
                "head cell row {row_index} col {col} has the expected fg"
            );
        }
    }
    assert_eq!(store.blocks[0].shape(0).cells(), 8);
    assert_eq!(store.blocks[0].rows(0), 2);
    assert_eq!(store.blocks[0].arrival(0), 2);
    store
        .check()
        .expect("the split colored open store is valid");
}

fn styles_held(store: &LineStore) -> usize {
    palette_snapshot(store).offsets.len / 4
}

/// A screen that grows takes the newest line back whole, and gives it again
/// to the same open block as it shrinks. Drawn anew each time in between, it
/// leaves the block the style it has last and none of those before.
#[test]
fn a_line_drawn_anew_at_each_height_change_leaves_only_its_last_style() {
    let color = |shade: u8| TermColor::Rgb {
        r: shade,
        g: 20,
        b: 30,
    };
    let mut em = emulator(80, 2, 10_000, b"a\r\nb\r\nc\r\nd");
    let ab = [(0, "a".to_string()), (1, "b".to_string())];
    assert_eq!(line_texts(em.store(), 80), ab);
    assert_eq!(styles_held(em.store()), 0);
    let made = em.store().blocks[0].made;

    // Eight colors, none, and the first again: its id is long given up.
    let shades = (1..=8).map(Some).chain([None, Some(1)]);
    for (cycle, shade) in shades.enumerate() {
        em.resize(80, 3);
        assert_eq!(em.store().lines(), 1, "cycle {cycle}: b is on the screen");
        let pen = shade.map_or(String::new(), |shade| format!("\x1b[38;2;{shade};20;30m"));
        feed(&mut em, format!("\x1b7\x1b[H{pen}b\x1b[m\x1b8").as_bytes());
        em.resize(80, 2);

        let store = em.store();
        assert_eq!(store.blocks.len(), 1, "cycle {cycle}");
        assert_eq!(store.blocks[0].made, made, "cycle {cycle}: the same block");
        // It panics unless the block is open still.
        let styles = usize::from(shade.is_some());
        assert_eq!(styles_held(store), styles, "cycle {cycle}");
        assert_eq!(line_texts(store, 80), ab, "cycle {cycle}");
        let drawn = em.view().row(1).cells()[0].fg();
        assert_eq!(
            drawn,
            shade.map_or(TermColor::Default, color),
            "cycle {cycle}"
        );
    }

    // The lines after it fill the block, which closes by itself.
    feed(&mut em, "\r\n".repeat(BLOCK_LINES).as_bytes());
    let block = &em.store().blocks[0];
    assert_eq!(block.made, made);
    let body = BlockView::of(closed_bytes(block).expect("a closed body"));
    assert_eq!(body.palette().offsets.len() / 4, 1, "the color of b alone");
    assert_eq!((body.line(0).text, body.line(1).text), ("a", "b"));
    assert_eq!(em.view().row(1).cells()[0].fg(), color(1));
}

#[test]
fn open_split_forgets_the_styles_of_the_tail_alone() {
    let shown = |store: &LineStore| {
        let (mut rows, mut starts) = (Vec::<Row>::new(), Vec::new());
        let mut walk = store.rows_from(0, 4).expect("the body is available");
        while walk
            .next_line(&mut rows, &mut starts)
            .expect("the body is available")
            .is_some()
        {}
        rows
    };
    let green = printed(b"\x1b[32ma", 4, 20);
    // The head shares the green of the line before and brings red; the blue
    // is the tail's alone.
    let long = printed(b"\x1b[32mab\x1b[31mcdefgh\x1b[34mij", 4, 20);
    assert_eq!(long.len(), 3);
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&green, 0, None);
    store.push(&long, 1, None);
    assert_eq!(styles_held(&store), 3);

    let tail = split_and_seal(&mut store);
    assert_eq!((tail.number, tail.rows.len()), (2, 1));
    assert_eq!(styles_held(&store), 2, "the blue went with the tail");
    let mut want = [&green[..], &long[..2]].concat();
    assert_same_rows(&shown(&store), &want, "the head keeps its colors");

    // The blue comes again, as a style of its own.
    let blue = printed(b"\x1b[34mz", 4, 20);
    store.push(&blue, tail.number, None);
    assert_eq!((store.blocks.len(), styles_held(&store)), (1, 3));
    want.extend_from_slice(&blue);
    assert_same_rows(&shown(&store), &want, "the next line has its color");

    // A line that left is not followed by another: the close forgets too.
    store.pull().expect("the newest line");
    store.blocks[0].close();
    let body = closed_bytes(&store.blocks[0]).expect("a closed body");
    assert_eq!(BlockView::of(body).palette().offsets.len() / 4, 2);
    want.truncate(3);
    assert_same_rows(&shown(&store), &want, "the closed lines keep theirs");
    store.check().expect("the split store is valid");
}

#[test]
fn open_split_defers_the_plain_prefix_until_the_next_push() {
    let long = printed(b"abcdefghij", 4, 20);
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&long, 0, Some(2));
    let made = store.blocks[0].made;
    let source = line_bytes(&store.blocks[0], 0);
    assert_eq!(source.0, "abcdefghij");

    let tail = store.split_last(1).expect("a valid open item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (1, 1, None));
    assert_eq!(texts(&tail.rows), ["ij"]);

    let block = &store.blocks[0];
    assert_eq!(block.made, made);
    assert_eq!(block.shape(0).cells(), 10);
    assert_eq!(block.rows(0), 2);
    assert_eq!(block.arrival(0), 2);
    assert_eq!(store.rows_at(4).expect("the body is available"), 2);
    assert_eq!(store.arrival(), 2);
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), 1);
    assert_eq!(store.first(), Some(0));
    assert_eq!(line_bytes(&store.blocks[0], 0), source);
    assert_eq!(line_texts(&store, 4), [(0, "abcdefgh".to_string())]);
    assert_eq!(scanned(&mut store), [(0, "abcdefgh".to_string())]);
    store.count(3).expect("the body is available");
    assert_eq!(store.blocks[0].counted(3), Some(3));
    assert_eq!(store.rows_at(3).expect("the body is available"), 3);
    assert_eq!(line_texts(&store, 3), [(0, "abcdefgh".to_string())]);
    store.check().expect("the deferred open store is valid");

    let next = printed(b"next", 4, 20);
    store.push(&next, 2, Some(1));
    assert_eq!(store.blocks.len(), 2);
    let block = &store.blocks[0];
    assert_eq!(block.made, made);
    assert_eq!(block.shape(0).cells(), 8);
    assert_eq!(block.rows(0), 2);
    assert_eq!(block.arrival(0), 2);
    let block = &store.blocks[1];
    assert_eq!(block.made, made + 1);
    assert_eq!(block.number(0), 2);
    assert_eq!((block.rows(0), block.arrival(0)), (1, 1));
    assert_eq!(store.rows_at(4).expect("the body is available"), 3);
    assert_eq!(store.arrival(), 3);
    assert_eq!(store.lines(), 2);
    assert_eq!(store.high(), 3);
    assert_eq!(
        line_texts(&store, 4),
        [(0, "abcdefgh".to_string()), (2, "next".to_string())]
    );
    assert_eq!(
        scanned(&mut store),
        [(0, "abcdefgh".to_string()), (2, "next".to_string())]
    );
    store.check().expect("the resolved open store is valid");
}
