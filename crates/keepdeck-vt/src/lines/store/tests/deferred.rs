use std::collections::BTreeSet;

use super::{
    assert_same_rows, assert_same_rows_from, line_bytes, line_texts, pair_store, scanned_toward,
    SPILL,
};
use crate::lines::pack::unpack_count;
use crate::lines::style::compared_links;
use crate::lines::tests::{printed, texts};
use crate::lines::{pack, Closed, LineStore, Returned, Scratch, Toward};
use crate::record::prepare_spill;
use crate::{Cell, Finished, LineNo, Row, RowId};

#[test]
fn deferred_plain_prefix_reads_and_resolves_with_a_neighbor_in_each_state() {
    let line_pos = |store: &LineStore, number: u64| -> (usize, usize) {
        for (at, block) in store.blocks.iter().enumerate() {
            for index in block.front..block.end {
                if block.number(index) == number {
                    return (at, index);
                }
            }
        }
        panic!("line {number} is not held");
    };
    let expected_rows = [
        (3_usize, vec!["abc", "def", "gh"], vec![0_u32, 3, 6]),
        (8, vec!["abcdefgh"], vec![0]),
        (4, vec!["abcd", "efgh"], vec![0, 4]),
    ];

    for state in 0..4 {
        let mut store = pair_store(2, state);
        store.count(3).expect("the body is available");
        let made = store.blocks[0].made;
        let full = line_bytes(&store.blocks[0], 1);
        assert_eq!(full.0, "abcdefghij", "state {state}: full source");
        assert_eq!(store.blocks[0].shape(1).cells(), 10, "state {state}");
        let counted = store
            .blocks
            .front()
            .and_then(|block| block.other.get())
            .expect("Counted before split");
        assert_eq!(
            (counted.width, counted.front, counted.end, counted.rows),
            (3, 0, 2, 5),
            "state {state}: Counted before split"
        );
        assert_eq!(
            store.rows_at(3).expect("the body is available"),
            5,
            "state {state}"
        );

        let tail = store.split_last(1).expect("a deferrable boundary");
        assert_eq!(
            (tail.number, tail.rows.len(), tail.arrival),
            (2, 1, None),
            "state {state}: tail"
        );
        assert_eq!(texts(&tail.rows), ["ij"], "state {state}: tail text");

        assert_eq!(store.blocks.len(), 1, "state {state}: deferred source");
        let block = &store.blocks[0];
        assert!(block.other.get().is_none(), "state {state}: Counted reset");
        assert_eq!(block.made, made, "state {state}: made");
        assert_eq!((block.front, block.end), (0, 2), "state {state}");
        assert_eq!((block.number(0), block.number(1)), (0, 1), "state {state}");
        assert_eq!(block.shape(1).cells(), 10, "state {state}: source cells");
        assert_eq!((block.rows(0), block.rows(1)), (1, 2), "state {state}");
        assert_eq!(
            (block.arrival(0), block.arrival(1)),
            (1, 2),
            "state {state}: arrival"
        );
        assert_eq!(
            line_bytes(&store.blocks[0], 1),
            full,
            "state {state}: bytes"
        );
        assert_eq!(
            store.rows_at(4).expect("the body is available"),
            3,
            "state {state}: rows at 4"
        );
        assert_eq!(store.arrival(), 3, "state {state}: store arrival");
        assert_eq!(store.lines(), 2, "state {state}");
        assert_eq!(store.high(), 2, "state {state}");
        assert_eq!(store.first(), Some(0), "state {state}");
        assert_eq!(
            scanned_toward(&mut store, 0, Toward::Newer),
            [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
            "state {state}: scan newer"
        );
        assert_eq!(
            scanned_toward(&mut store, 1, Toward::Older),
            [(1, "abcdefgh".to_string()), (0, "ab".to_string())],
            "state {state}: scan older"
        );

        assert_eq!(
            store.close_frame(2),
            Closed::Nothing,
            "state {state}: empty close_frame"
        );
        assert_eq!(
            store.blocks[0].shape(1).cells(),
            10,
            "state {state}: still deferred"
        );
        assert_eq!(
            line_bytes(&store.blocks[0], 1),
            full,
            "state {state}: bytes after close_frame"
        );
        store.check().expect("the deferred store is valid");

        for (width, want_rows, want_starts) in &expected_rows {
            let rows_want = want_rows.len() as u64;
            assert_eq!(
                store.rows_at(*width).expect("the body is available"),
                1 + rows_want,
                "state {state} width {width}: rows_at"
            );
            assert_eq!(
                store.index_of(1, 0, *width).expect("the body is available"),
                1,
                "state {state} width {width}: index_of"
            );
            let mut rows = Vec::new();
            let mut starts = Vec::new();
            assert_eq!(
                store
                    .rows_from(1, *width)
                    .expect("the body is available")
                    .next_line(&mut rows, &mut starts)
                    .expect("the body is available"),
                Some((1, 0)),
                "state {state} width {width}: rows_from"
            );
            assert_eq!(
                texts(&rows),
                *want_rows,
                "state {state} width {width}: row texts"
            );
            assert_eq!(
                starts, *want_starts,
                "state {state} width {width}: row starts"
            );
            assert_eq!(
                line_texts(&store, *width),
                [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
                "state {state} width {width}: line texts"
            );
            if *width != 4 {
                store.count(*width).expect("the body is available");
                let counted = store
                    .blocks
                    .front()
                    .and_then(|block| block.other.get())
                    .expect("Counted after split");
                assert_eq!(
                    (counted.width, counted.front, counted.end, counted.rows),
                    (*width, 0, 2, 1 + rows_want),
                    "state {state} width {width}: Counted"
                );
                assert_eq!(
                    store.blocks[0].counted(*width),
                    Some(1 + rows_want),
                    "state {state} width {width}: counted query"
                );
                assert_eq!(
                    store.rows_at(*width).expect("the body is available"),
                    1 + rows_want,
                    "state {state} width {width}: rows_at after count"
                );
            }
        }
        assert_eq!(
            line_texts(&store, 4),
            [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
            "state {state}: back at original width"
        );
        assert_eq!(
            store.rows_at(4).expect("the body is available"),
            3,
            "state {state}: original rows_at"
        );
        store.check().expect("the deferred store is valid");
    }

    for state in 0..4 {
        for action in 0..3 {
            let mut store = pair_store(2, state);
            store.count(3).expect("the body is available");
            let tail = store.split_last(1).expect("a deferrable boundary");
            assert_eq!((tail.number, tail.rows.len()), (2, 1));
            match action {
                0 => {
                    store.set_width(3).expect("the body is available");
                    let (at, index) = line_pos(&store, 1);
                    assert_eq!(
                        store.blocks[at].shape(index).cells(),
                        8,
                        "state {state}: set_width sealed the prefix"
                    );
                    assert_eq!(
                        line_bytes(&store.blocks[at], index).0,
                        "abcdefgh",
                        "state {state}: no tail after set_width"
                    );
                    assert_eq!(
                        line_texts(&store, 3),
                        [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
                        "state {state}: set_width texts"
                    );
                    assert_eq!(
                        scanned_toward(&mut store, 0, Toward::Newer),
                        [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
                        "state {state}: set_width scan"
                    );
                    assert_eq!(
                        store.rows_at(3).expect("the body is available"),
                        4,
                        "state {state}: set_width rows"
                    );
                    assert_eq!(store.arrival(), 3, "state {state}: set_width arrival");
                    store.set_width(4).expect("the body is available");
                    let (at, index) = line_pos(&store, 1);
                    assert_eq!(
                        store.blocks[at].shape(index).cells(),
                        8,
                        "state {state}: prefix stays after returning"
                    );
                    assert_eq!(
                        store.rows_at(4).expect("the body is available"),
                        3,
                        "state {state}: returned rows"
                    );
                    assert_eq!(
                        line_texts(&store, 4),
                        [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
                        "state {state}: returned texts"
                    );
                    store.check().expect("the resolved store is valid");
                }
                1 => {
                    let pulled = store.pull().expect("the prefix line");
                    assert_eq!(
                        (pulled.number, pulled.rows.len(), pulled.arrival),
                        (1, 2, Some(2)),
                        "state {state}: pull"
                    );
                    assert_eq!(
                        texts(&pulled.rows),
                        ["abcd", "efgh"],
                        "state {state}: pulled rows"
                    );
                    assert_eq!(store.lines(), 1, "state {state}: pull lines");
                    assert_eq!(store.first(), Some(0), "state {state}: pull first");
                    assert_eq!(
                        line_texts(&store, 4),
                        [(0, "ab".to_string())],
                        "state {state}: after pull"
                    );
                    assert_eq!(
                        scanned_toward(&mut store, 0, Toward::Newer),
                        [(0, "ab".to_string())],
                        "state {state}: pull scan"
                    );
                    store.check().expect("the pulled store is valid");
                }
                _ => {
                    store.set_aside(2);
                    assert!(store.has_pending(), "state {state}: pending");
                    assert_eq!(store.lines(), 0, "state {state}: aside lines");
                    let pending = store.pending.as_ref().expect("pending blocks");
                    let mut kept = Vec::new();
                    for block in &pending.blocks {
                        for index in block.front..block.end {
                            kept.push((
                                block.number(index),
                                block.shape(index).cells(),
                                line_bytes(block, index).0,
                            ));
                        }
                    }
                    assert_eq!(
                        kept,
                        [(0, 2, "ab".to_string()), (1, 8, "abcdefgh".to_string())],
                        "state {state}: no tail after set_aside"
                    );
                    store.check().expect("the aside store is valid");
                }
            }
        }
    }
}

#[test]
fn foreground_eviction_keeps_the_deferred_prefix_and_l_eviction_or_pass_drops_it() {
    for state in 0..4 {
        let mut store = pair_store(2, state);
        let made = store.blocks[0].made;
        let next_made = store.made;
        let tail = store.split_last(1).expect("a deferrable boundary");
        assert_eq!(
            (tail.number, tail.rows.len(), tail.arrival),
            (2, 1, None),
            "state {state}: tail"
        );

        store.set_limit(2);
        assert_eq!(store.fit(0), 0, "state {state}: front eviction");
        assert_eq!(store.lines(), 1, "state {state}: remaining line");
        assert_eq!(store.first(), Some(1), "state {state}: first");
        assert_eq!(
            store.rows_at(4).expect("the body is available"),
            2,
            "state {state}: remaining rows"
        );
        assert_eq!(store.arrival(), 2, "state {state}: remaining arrival");
        let block = &store.blocks[0];
        assert_eq!(block.made, made, "state {state}: source serial");
        assert_eq!((block.front, block.end), (1, 2), "state {state}");
        assert_eq!(block.shape(1).cells(), 10, "state {state}: clip");
        assert_eq!(block.rows(1), 2, "state {state}: prefix rows");
        assert_eq!(block.arrival(1), 2, "state {state}: prefix arrival");
        assert_eq!(
            line_bytes(block, 1).0,
            "abcdefghij",
            "state {state}: full source"
        );
        assert_eq!(
            line_texts(&store, 4),
            [(1, "abcdefgh".to_string())],
            "state {state}: visible prefix"
        );
        assert_eq!(
            scanned_toward(&mut store, 0, Toward::Newer),
            [(1, "abcdefgh".to_string())],
            "state {state}: newer"
        );
        assert_eq!(
            scanned_toward(&mut store, 1, Toward::Older),
            [(1, "abcdefgh".to_string())],
            "state {state}: older"
        );
        store.check().expect("the front-evicted store is valid");

        store.set_limit(1);
        assert_eq!(store.fit(0), 0, "state {state}: L eviction");
        assert_eq!(store.lines(), 0, "state {state}: lines gone");
        assert_eq!(
            store.rows_at(4).expect("the body is available"),
            0,
            "state {state}: rows gone"
        );
        assert_eq!(store.arrival(), 0, "state {state}: arrival gone");
        assert_eq!(store.first(), None, "state {state}: no first line");
        assert_eq!(
            store.made, next_made,
            "state {state}: discarded L rewritten"
        );
        assert!(line_texts(&store, 4).is_empty(), "state {state}: old text");
        assert!(
            scanned_toward(&mut store, 0, Toward::Newer).is_empty(),
            "state {state}: newer old text"
        );
        assert!(
            scanned_toward(&mut store, 1, Toward::Older).is_empty(),
            "state {state}: older old text"
        );
        store.check().expect("the L-evicted store is valid");

        let mut store = pair_store(2, state);
        let next_made = store.made;
        let tail = store.split_last(1).expect("a deferrable boundary");
        assert_eq!(
            (tail.number, tail.rows.len(), tail.arrival),
            (2, 1, None),
            "state {state}: pass tail"
        );
        store.pass(5);
        assert_eq!(store.lines(), 0, "state {state}: pass lines");
        assert_eq!(
            store.rows_at(4).expect("the body is available"),
            0,
            "state {state}: pass rows"
        );
        assert_eq!(store.arrival(), 0, "state {state}: pass arrival");
        assert_eq!(store.first(), None, "state {state}: pass first");
        assert_eq!(store.high(), 6, "state {state}: pass high");
        assert_eq!(store.made, next_made, "state {state}: pass rewrite");
        assert!(line_texts(&store, 4).is_empty(), "state {state}: pass text");
        assert!(
            scanned_toward(&mut store, 0, Toward::Newer).is_empty(),
            "state {state}: pass newer"
        );
        assert!(
            scanned_toward(&mut store, 1, Toward::Older).is_empty(),
            "state {state}: pass older"
        );
        store.check().expect("the passed store is valid");
    }
}

#[test]
fn cold_packed_deferred_prefix_counts_unpacks_without_cached_reads() {
    let mut store = pair_store(2, 2);
    let before = unpack_count();
    let tail = store.split_last(1).expect("a deferrable boundary");
    let split_unpacks = unpack_count() - before;
    assert_eq!(split_unpacks, 1, "a cold packed split_last unpacks once");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_eq!(texts(&tail.rows), ["ij"]);
    store.check().expect("the cold split store is valid");

    let mut store = pair_store(2, 2);
    let tail = store.split_last(1).expect("a deferrable boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    let before = unpack_count();
    store.push(&printed(b"next", 4, 20), 3, Some(1));
    let push_unpacks = unpack_count() - before;
    assert_eq!(push_unpacks, 0, "the push after split unpacks nothing more");
    assert_eq!(
        line_texts(&store, 4),
        [
            (0, "ab".to_string()),
            (1, "abcdefgh".to_string()),
            (3, "next".to_string())
        ],
        "pushed content"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        4,
        "pushed rows"
    );
    assert_eq!(store.arrival(), 4, "pushed arrival");
    store.check().expect("the pushed store is valid");

    let mut store = pair_store(2, 2);
    let tail = store.split_last(1).expect("a deferrable boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    let block_made = store.blocks[0].made;
    store.cache.forget(block_made);
    let next_made = store.made;
    store.set_limit(1);
    let before = unpack_count();
    let over = store.fit(0);
    let delete_unpacks = unpack_count() - before;
    assert_eq!(over, 0, "the low limit evicts");
    assert_eq!(delete_unpacks, 0, "low-limit deletion unpacks nothing");
    assert_eq!(store.lines(), 0, "low-limit deletion lines");
    assert_eq!(store.made, next_made, "low-limit deletion rewrite");
    assert!(line_texts(&store, 4).is_empty(), "low-limit deletion text");
    store.check().expect("the low-limit store is valid");
}

#[test]
fn late_pack_and_spill_finish_while_the_prefix_is_deferred() {
    let next = printed(b"next", 4, 20);

    let mut store = pair_store(2, 1);
    let made = store.blocks[0].made;
    let job = store.take_pack_job().expect("the closed source is offered");
    let tail = store.split_last(1).expect("a deferrable boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    store.install(pack(&job));
    assert_eq!(store.blocks.len(), 1, "pack kept the deferred source");
    assert_eq!(store.blocks[0].made, made, "pack kept the source serial");
    assert_eq!(store.blocks[0].shape(1).cells(), 10, "pack source cells");
    assert_eq!(
        line_bytes(&store.blocks[0], 1).0,
        "abcdefghij",
        "pack full source"
    );
    assert_eq!(
        line_texts(&store, 4),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
        "pack visible content"
    );
    assert_eq!(
        scanned_toward(&mut store, 0, Toward::Newer),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
        "pack scan"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        3,
        "pack rows"
    );
    assert_eq!(store.arrival(), 3, "pack arrival");
    assert_eq!(store.lines(), 2, "pack lines");
    store.check().expect("the packed deferred store is valid");

    store.push(&next, 3, Some(1));
    assert_eq!(
        line_texts(&store, 4),
        [
            (0, "ab".to_string()),
            (1, "abcdefgh".to_string()),
            (3, "next".to_string())
        ],
        "pack resolved content"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        4,
        "pack resolved rows"
    );
    assert_eq!(store.arrival(), 4, "pack resolved arrival");
    assert_eq!(store.lines(), 3, "pack resolved lines");
    assert_eq!(store.high(), 4, "pack resolved high");
    store.check().expect("the resolved packed store is valid");

    let mut store = pair_store(2, 2);
    let made = store.blocks[0].made;
    let next_made = store.made;
    let job = store
        .take_spill_job(SPILL, 0)
        .expect("the packed source is offered");
    let receipt = prepare_spill(&job).expect("prepared spill").confirm();
    let tail = store.split_last(1).expect("a deferrable boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_eq!(
        store.finish_spill(receipt),
        Finished::Accepted,
        "the old spill finishes under the clip"
    );
    assert_eq!(store.blocks.len(), 1, "spill kept the deferred source");
    assert_eq!(store.blocks[0].made, made, "spill kept the source serial");
    assert_eq!(store.made, next_made, "spill made no new block yet");
    assert_eq!(store.blocks[0].shape(1).cells(), 10, "spill source cells");
    assert_eq!(
        line_bytes(&store.blocks[0], 1).0,
        "abcdefghij",
        "spill full source"
    );
    assert_eq!(
        line_texts(&store, 4),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
        "spill visible content"
    );
    assert_eq!(
        scanned_toward(&mut store, 0, Toward::Newer),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
        "spill scan"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        3,
        "spill rows"
    );
    assert_eq!(store.arrival(), 3, "spill arrival");
    assert_eq!(store.lines(), 2, "spill lines");
    store.check().expect("the recorded deferred store is valid");

    store.push(&next, 3, Some(1));
    assert_eq!(
        line_texts(&store, 4),
        [
            (0, "ab".to_string()),
            (1, "abcdefgh".to_string()),
            (3, "next".to_string())
        ],
        "spill resolved content"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        4,
        "spill resolved rows"
    );
    assert_eq!(store.arrival(), 4, "spill resolved arrival");
    assert_eq!(store.lines(), 3, "spill resolved lines");
    assert_eq!(store.high(), 4, "spill resolved high");
    store.check().expect("the resolved recorded store is valid");
}

#[test]
fn a_deferred_split_records_k_and_free_cells() {
    let defer = |width0: usize, rows: &[Row]| {
        let mut store = LineStore::new(usize::MAX, width0);
        store.push(rows, 0, Some(1));
        store.set_width(4).expect("the body is available");
        let _tail = store.split_last(1).expect("a deferrable boundary");
        store
    };

    let rows = printed(b"ab\x1b[3Ccd", 8, 20);
    let store = defer(8, &rows);
    let clip = store.clip.expect("the split is deferred");
    assert_eq!((clip.k, clip.free), (4, 2), "empty cells before k");
    store.check().expect("the deferred store is valid");

    let rows = printed(b"ab  \x1b[1Ccd", 8, 20);
    assert!(
        rows[0].cells()[2..=3]
            .iter()
            .all(|cell| cell.has_content() && cell.base() == ' '),
        "cells two and three hold printed spaces"
    );
    let store = defer(8, &rows);
    let clip = store.clip.expect("the split is still deferred");
    assert_eq!((clip.k, clip.free), (4, 0), "printed spaces are content");
    store.check().expect("the deferred store is valid");

    let rows = printed(b"ab\x1b[44m\x1b[2X\x1b[0m\x1b[2Ccd", 8, 20);
    assert!(
        rows[0].cells()[2..=3]
            .iter()
            .all(|cell| !cell.has_content() && *cell != Cell::default()),
        "cells two and three are styled empty cells"
    );
    let store = defer(8, &rows);
    let clip = store.clip.expect("the styled split is deferred");
    assert_eq!(
        (clip.k, clip.free),
        (4, 2),
        "styled empty cells are still empty"
    );
    store.check().expect("the deferred store is valid");

    let rows = printed(b"a\x1b[8Cb", 12, 20);
    let cells = rows[0].cells();
    assert_eq!(cells[0].base(), 'a');
    assert!(
        cells[1..=8].iter().all(|cell| !cell.has_content()),
        "eight empty cells stand between a and b"
    );
    assert_eq!(
        cells[1..8]
            .iter()
            .filter(|cell| !cell.has_content())
            .count(),
        7,
        "seven empty cells precede k=8"
    );
    assert_eq!(cells[9].base(), 'b');
    let store = defer(12, &rows);
    assert_eq!(
        line_bytes(&store.blocks[0], 0).2,
        [1, 0, 8],
        "k cuts inside the eight-cell EMPTY_RUN"
    );
    let clip = store.clip.expect("the long empty run is deferred");
    assert_eq!((clip.k, clip.free), (8, 4), "seven empties capped at W=4");
    store.check().expect("the deferred store is valid");
}

#[test]
fn boundary_rejects_the_inside_of_a_wide_sign_and_accepts_its_end() {
    let rows = printed("ab中cd".as_bytes(), 8, 20);
    assert_eq!(rows.len(), 1);
    let cells = rows[0].cells();
    assert!(cells[2].is_wide());
    assert_eq!(cells[2].base(), '中');
    assert!(cells[3].is_spacer());
    assert_eq!(cells[4].base(), 'c');

    let mut scratch = Scratch::default();
    let text = scratch.text(&rows);
    assert_eq!(text.boundary(3), None, "k=3 is inside 中");
    assert_eq!(text.boundary(4), Some(0), "k=4 starts c after 中");
}

#[test]
fn a_second_split_moves_the_boundary_and_keeps_the_line_whole() {
    let long = printed(b"abcdefghij", 4, 20);
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&long, 0, Some(2));
    let source = line_bytes(&store.blocks[0], 0);

    let first = store.split_last(1).expect("the first split is deferrable");
    assert_eq!(
        (first.number, first.rows.len(), first.arrival),
        (1, 1, None)
    );
    assert_eq!(texts(&first.rows), ["ij"], "first tail");
    assert_eq!(store.blocks[0].shape(0).cells(), 10, "still full source");
    assert_eq!(store.blocks[0].rows(0), 2, "deferred prefix rows");
    let clip = store.clip.expect("the first boundary is deferred");
    assert_eq!(
        (clip.k, clip.free),
        (8, 0),
        "the first boundary is on eight with no free cells"
    );
    assert_eq!(
        line_texts(&store, 4),
        [(0, "abcdefgh".to_string())],
        "the first visible prefix"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        2,
        "deferred store rows"
    );
    assert_eq!(store.arrival(), 2, "deferred arrival");
    store.check().expect("the first deferred store is valid");

    let second = store.split_last(1).expect("the second split succeeds");
    assert_eq!(
        (second.number, second.rows.len(), second.arrival),
        (1, 1, None)
    );
    assert_eq!(texts(&second.rows), ["efgh"], "second tail");
    assert_eq!(store.blocks.len(), 1, "one source block remains");
    let block = &store.blocks[0];
    assert_eq!(block.made, 0, "same source block serial");
    assert_eq!((block.front, block.end), (0, 1), "one held line");
    assert_eq!(block.shape(0).cells(), 10, "the line is still whole");
    assert_eq!((block.rows(0), block.arrival(0)), (1, 2), "L contribution");
    assert_eq!(line_bytes(block, 0), source, "the body is untouched");
    let clip = store.clip.expect("the second boundary is deferred");
    assert_eq!(
        (clip.k, clip.free, clip.owed),
        (4, 0, 1),
        "one boundary, moved"
    );
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        1,
        "store rows"
    );
    assert_eq!(store.arrival(), 1, "store arrival");
    assert_eq!(store.lines(), 1, "store lines");
    assert_eq!(store.high(), 1, "store high");
    assert_eq!(
        line_texts(&store, 4),
        [(0, "abcd".to_string())],
        "visible head"
    );
    assert_eq!(
        scanned_toward(&mut store, 0, Toward::Newer),
        [(0, "abcd".to_string())],
        "newer scan has no issued part"
    );
    assert_eq!(
        scanned_toward(&mut store, 1, Toward::Older),
        [(0, "abcd".to_string())],
        "older scan has no issued part"
    );
    store.check().expect("the twice-split store is valid");

    assert!(store.resolve_clip(), "the prefix is written");
    let block = &store.blocks[0];
    assert_eq!((block.rows(0), block.arrival(0)), (1, 1), "written once");
    assert_eq!(line_bytes(block, 0).0, "abcd", "only the head remains");
    assert_eq!(store.arrival(), 1, "the limit counts the same rows");
    store.check().expect("the sealed store is valid");
}

/// Line 1, `abcdefghij` in 3 rows, with its last two rows taken one by one:
/// the store and those rows, upper first.
fn twice_split(state: usize) -> (LineStore, Row, Row) {
    let mut store = pair_store(3, state);
    let mut take = || {
        let mut tail = store.split_last(1).expect("a deferrable boundary");
        tail.rows.pop().expect("the tail's row")
    };
    let (lower, upper) = (take(), take());
    assert_eq!(texts(&[upper.clone(), lower.clone()]), ["efgh", "ij"]);
    (store, upper, lower)
}

#[test]
fn a_tail_that_comes_back_unchanged_makes_its_line_whole_in_each_state() {
    for state in 0..4 {
        let untouched = pair_store(3, state);
        let (mut store, upper, lower) = twice_split(state);
        let clip = store.clip.expect("a boundary stands");
        assert_eq!((clip.k, clip.owed), (4, 2), "state {state}: both taken");
        assert_eq!(store.arrival(), 2, "state {state}: both taken");

        assert_eq!(
            store.return_tail(std::slice::from_ref(&upper), false),
            Some(Returned::Part),
            "state {state}"
        );
        let clip = store.clip.expect("a boundary stands");
        assert_eq!((clip.k, clip.owed), (8, 1), "state {state}: one back");
        assert_eq!(store.arrival(), 3, "state {state}: one back");
        assert_eq!(store.rows_at(4), Ok(3), "state {state}: one back");
        assert_eq!(
            line_texts(&store, 4),
            [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
            "state {state}: one back"
        );
        store.check().expect("the store is valid with one row back");

        assert_eq!(
            store.return_tail(std::slice::from_ref(&lower), true),
            Some(Returned::Whole { number: 1 }),
            "state {state}"
        );
        assert_eq!(store.clip, None, "state {state}: whole");
        assert_eq!(store.arrival(), untouched.arrival(), "state {state}: whole");
        assert_eq!(
            store.rows_at(4),
            untouched.rows_at(4),
            "state {state}: whole"
        );
        assert_eq!(store.blocks[0].made, untouched.blocks[0].made);
        assert_eq!(
            line_bytes(&store.blocks[0], 1),
            line_bytes(&untouched.blocks[0], 1),
            "state {state}: the body was never written anew"
        );
        assert_eq!(line_texts(&store, 4), line_texts(&untouched, 4));
        store.check().expect("the whole store is valid");

        let (mut store, upper, lower) = twice_split(state);
        assert_eq!(
            store.return_tail(&[upper, lower], true),
            Some(Returned::Whole { number: 1 }),
            "state {state}: both at once"
        );
        assert_eq!(store.arrival(), untouched.arrival(), "state {state}");
        assert_eq!(line_texts(&store, 4), line_texts(&untouched, 4));
        store.check().expect("the store is valid with both back");
    }
}

#[test]
fn a_changed_tail_does_not_come_back_and_changes_nothing() {
    let wrapped = |bytes: &[u8]| {
        let row = printed(bytes, 4, 20).remove(0);
        Row::of(row.cells().to_vec(), true)
    };
    let (_, upper, lower) = twice_split(0);
    let both = |upper: &Row, lower: &Row| vec![upper.clone(), lower.clone()];
    let cases = [
        ("a letter", both(&upper, &wrapped(b"iJ")), true),
        ("an attribute", both(&upper, &wrapped(b"i\x1b[1mj")), true),
        (
            "a broken wrap",
            both(&upper, &Row::of(lower.cells().to_vec(), false)),
            true,
        ),
        ("a line cut short", vec![upper.clone()], true),
        ("a line grown longer", both(&upper, &lower), false),
        ("the upper row deleted", vec![lower.clone()], true),
        ("no row", Vec::new(), false),
    ];
    for (what, rows, ended) in cases {
        let (mut store, ..) = twice_split(0);
        let clip = store.clip;
        assert_eq!(store.return_tail(&rows, ended), None, "{what}");
        assert_eq!(store.clip, clip, "{what}: the boundary stands");
        assert_eq!(store.arrival(), 2, "{what}");
        assert_eq!(
            line_texts(&store, 4),
            [(0, "ab".to_string()), (1, "abcd".to_string())],
            "{what}"
        );
        store.check().expect("the store is valid after a refusal");
    }

    // The same text and attributes written again are the row as it was.
    let (mut store, ..) = twice_split(0);
    assert_eq!(
        store.return_tail(&both(&wrapped(b"efgh"), &wrapped(b"ij")), true),
        Some(Returned::Whole { number: 1 })
    );
}

/// A store at 4 columns of one line, `bytes` in 3 rows there.
fn three_rows(bytes: &[u8]) -> LineStore {
    let rows = printed(bytes, 4, 20);
    assert_eq!(rows.len(), 3, "three rows");
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&rows, 0, None);
    store
}

/// The same with its last two rows taken, and those rows.
fn three_rows_split(bytes: &[u8]) -> (LineStore, Vec<Row>) {
    let mut store = three_rows(bytes);
    let tail = store.split_last(2).expect("a deferrable boundary");
    let clip = store.clip.expect("a boundary stands");
    assert_eq!((clip.k, clip.owed, store.arrival()), (4, 2, 1));
    (store, tail.rows)
}

#[test]
fn a_styled_tail_that_comes_back_unchanged_makes_its_line_whole() {
    // The line, and its cell the last row starts at.
    let cases: [(&str, &[u8], u32); 14] = [
        ("one colour", b"\x1b[31mabcdefghij", 8),
        (
            "empty cells with a background, at a row's end too",
            b"abcdefghi\x1b[2;3H\x1b[44m\x1b[2X\x1b[3;2H\x1b[2X",
            8,
        ),
        (
            "flags and an underline's colour",
            b"\x1b[1;4;58;5;3mabcdefghij",
            8,
        ),
        (
            "a style from each row's start",
            b"abcd\x1b[31mefgh\x1b[32mij",
            8,
        ),
        ("a style from within a row", b"abcde\x1b[31mfghi\x1b[7mj", 8),
        (
            "a link in the head alone",
            b"\x1b]8;;http://a\x07ab\x1b]8;;\x07cdefghij",
            8,
        ),
        ("one link", b"\x1b]8;;http://a\x07abcdefghij", 8),
        (
            "a link over the rows' ends",
            b"abc\x1b]8;;http://a\x07defghi\x1b]8;;\x07j",
            8,
        ),
        (
            "two links in a row",
            b"abcdefgh\x1b]8;;http://a\x07i\x1b]8;;http://b\x07j",
            8,
        ),
        ("wide signs", "界界界界界".as_bytes(), 8),
        (
            "wide signs with a link",
            "界界\x1b]8;;http://a\x07界界界".as_bytes(),
            8,
        ),
        (
            "a link in the gap before a wide sign",
            "abcda界\x1b]8;;http://a\x07界".as_bytes(),
            7,
        ),
        (
            "a gap of another link than the sign after it",
            "abcda界\x1b]8;;http://a\x07界\x1b[3;1H\x1b]8;;http://b\x07界".as_bytes(),
            7,
        ),
        (
            "a background in the gap before a wide sign",
            "abcda界\x1b[44m界".as_bytes(),
            7,
        ),
    ];
    for (what, bytes, last) in cases {
        let untouched = three_rows(bytes);
        for way in ["at once", "row by row", "taken row by row", "printed anew"] {
            let what = format!("{what}, {way}");
            let (mut store, mut tail) = three_rows_split(bytes);
            if way == "taken row by row" {
                store = three_rows(bytes);
                let mut take = || store.split_last(1).expect("a deferrable boundary").rows;
                let (lower, upper) = (take(), take());
                let taken = [upper, lower].concat();
                assert_same_rows(&taken, &tail, &what);
                tail = taken;
            }
            if way == "printed anew" {
                tail = printed(bytes, 4, 20).split_off(1);
            }
            let rest = if way == "row by row" {
                let part = store.return_tail(&tail[..1], false);
                assert_eq!(part, Some(Returned::Part), "{what}");
                assert_eq!(store.clip.map(|clip| clip.k), Some(last), "{what}");
                store.check().expect("the store is valid with one row back");
                &tail[1..]
            } else {
                &tail[..]
            };
            assert_eq!(
                store.return_tail(rest, true),
                Some(Returned::Whole { number: 0 }),
                "{what}"
            );
            assert_eq!(store.clip, None, "{what}");
            assert_eq!(store.arrival(), 3, "{what}");
            assert_same_rows_from(&store, &untouched, 4);
            store.check().expect("the whole store is valid");
        }
    }
}

#[test]
fn a_tail_of_another_style_or_link_does_not_come_back() {
    // The line, and the one whose last two rows are on the screen now.
    let cases: [(&str, &[u8], &[u8]); 14] = [
        (
            "a colour",
            b"\x1b[31mabcdefghij",
            b"\x1b[31mabcdefgh\x1b[32mij",
        ),
        (
            "an empty cell's background",
            b"abcdefghi\x1b[44m\x1b[2X",
            b"abcdefghi\x1b[45m\x1b[2X",
        ),
        (
            "a space for an empty cell",
            b"abcdefghi\x1b[44m\x1b[2X",
            b"abcdefghi\x1b[44m  ",
        ),
        (
            "a flag taken off",
            b"\x1b[1mabcdefghij",
            b"\x1b[1mabcdefgh\x1b[mij",
        ),
        (
            "an underline's colour",
            b"\x1b[4;58;5;3mabcdefghij",
            b"\x1b[4;58;5;3mabcdefgh\x1b[58;5;4mij",
        ),
        ("a letter", b"\x1b[31mabcdefghij", b"\x1b[31mabcdefghiJ"),
        (
            "a mark put on",
            b"abcdefghij",
            "abcdefghij\u{301}".as_bytes(),
        ),
        (
            "a link's address",
            b"abcdefgh\x1b]8;;http://a\x07ij",
            b"abcdefgh\x1b]8;;http://b\x07ij",
        ),
        (
            "the address of one cell",
            b"abcdefgh\x1b]8;;http://a\x07ij",
            b"abcdefgh\x1b]8;;http://a\x07i\x1b]8;;http://b\x07j",
        ),
        (
            "a link put on",
            b"abcdefghij",
            b"abcdefgh\x1b]8;;http://a\x07ij",
        ),
        // The gap before a wide sign, which itself is printed again as it was.
        (
            "the address of a gap",
            "abcda界\x1b]8;;http://a\x07界".as_bytes(),
            "abcda界\x1b]8;;http://b\x07界\x1b[3;1H\x1b]8;;http://a\x07界".as_bytes(),
        ),
        (
            "a link put on a gap",
            "abcda界界".as_bytes(),
            "abcda界\x1b]8;;http://a\x07界\x1b[3;1H\x1b]8;;\x07界".as_bytes(),
        ),
        (
            "a link taken off a gap",
            "abcda界\x1b]8;;http://a\x07界".as_bytes(),
            "abcda界界\x1b[3;1H\x1b]8;;http://a\x07界".as_bytes(),
        ),
        (
            "a link taken off",
            b"abcdefgh\x1b]8;;http://a\x07ij",
            b"abcdefghij",
        ),
    ];
    for (what, bytes, now) in cases {
        let (mut store, _) = three_rows_split(bytes);
        let (untouched, _) = three_rows_split(bytes);
        let rows = &printed(now, 4, 20)[1..];
        assert_eq!(store.return_tail(rows, true), None, "{what}");
        assert_eq!(store.clip, untouched.clip, "{what}: the boundary stands");
        assert_eq!(store.arrival(), 1, "{what}");
        assert_same_rows_from(&store, &untouched, 4);
        store.check().expect("the store is valid after a refusal");
    }
}

/// Each gap has the link of the sign that left it, which is not the first's.
#[test]
fn each_gap_that_comes_back_is_compared_by_its_own_link() {
    let line = "abc\x1b]8;;http://a\x07界a\x1b]8;;http://b\x07界".as_bytes();
    for by_row in [false, true] {
        let mut store = three_rows(line);
        let tail = store.split_last(2).expect("a deferrable boundary").rows;
        assert_eq!(store.clip.map(|clip| clip.k), Some(3));
        let mut rest = &tail[..];
        if by_row {
            let part = store.return_tail(&tail[..1], false);
            assert_eq!(part, Some(Returned::Part));
            assert_eq!(store.clip.map(|clip| clip.k), Some(6));
            rest = &tail[1..];
        }
        let whole = store.return_tail(rest, true);
        assert_eq!(whole, Some(Returned::Whole { number: 0 }), "{by_row}");
        store.check().expect("the whole store is valid");
    }
}

/// Ten letters, each after `on` for its place, even or odd.
fn by_turns(on: [&str; 2]) -> String {
    let letters = "abcdefghij".char_indices();
    letters
        .map(|(at, letter)| format!("{}{letter}", on[at % 2]))
        .collect()
}

/// One link drawn in two colours by turns.
fn two_coloured_link() -> String {
    format!("\x1b]8;;http://a\x07{}", by_turns(["\x1b[31m", "\x1b[32m"]))
}

#[test]
fn an_address_is_laid_out_once_for_each_style_it_is_drawn_in() {
    let two_links = by_turns(["\x1b]8;;http://a\x07", "\x1b]8;;http://b\x07"]);
    for line in [two_coloured_link(), two_links] {
        let printed = printed(line.as_bytes(), 4, 20);
        // Told apart by their place in memory while the rows are held.
        let addresses = |rows: &[Row]| {
            let cells = rows.iter().flat_map(Row::cells);
            let places = cells.filter_map(|cell| cell.hyperlink().map(str::as_ptr));
            places.collect::<BTreeSet<_>>().len()
        };

        let (_, tail) = three_rows_split(line.as_bytes());
        assert_same_rows(&tail, &printed[1..], "the tail");
        assert_eq!(addresses(&tail), 2, "the tail's 6 cells: {line:?}");

        let store = three_rows(line.as_bytes());
        let second = RowId {
            line: LineNo(0),
            sub: 1,
        };
        let mut read = Vec::new();
        store
            .full_from(second, 4, usize::MAX)
            .expect("a held line")
            .visit_within(1, |_, _, _, row| read.push(row))
            .expect("the body is available");
        assert_same_rows(&read, &printed[1..2], "the row");
        assert_eq!(addresses(&read), 2, "the row's 4 cells: {line:?}");
    }
}

#[test]
fn a_link_is_compared_once_for_each_style_it_is_drawn_in() {
    let line = two_coloured_link();
    let (mut store, _) = three_rows_split(line.as_bytes());
    // Printed anew, the six cells of the tail have one address in memory.
    let tail = &printed(line.as_bytes(), 4, 20)[1..];
    let before = compared_links();
    assert_eq!(
        store.return_tail(tail, true),
        Some(Returned::Whole { number: 0 })
    );
    assert_eq!(compared_links() - before, 2);
}

#[test]
fn a_boundary_on_a_line_wider_when_it_arrived_counts_the_rows_of_its_head() {
    // 20 cells in 2 rows of 10, 5 rows of 4: heads of 16, 12, 8 and 4 cells.
    let mut store = LineStore::new(usize::MAX, 10);
    store.push(&printed(b"abcdefghijklmnopqrst", 10, 40), 0, None);
    store.set_width(4).expect("the body is available");
    for counted in [2, 2, 1, 1] {
        store.split_last(1).expect("a deferrable boundary");
        assert_eq!(store.arrival(), counted);
        store.check().expect("the divided store is valid");
    }
}

#[test]
fn a_unit_line_stays_whole_with_a_boundary_until_it_is_written() {
    let rows = printed("ab中ef".as_bytes(), 8, 20);
    assert_eq!(rows.len(), 1, "the unit line arrives on one row");
    let mut store = LineStore::new(usize::MAX, 8);
    store.push(&rows, 0, Some(1));
    assert!(store.blocks[0].shape(0).has_unit(), "the line holds a unit");
    store.set_width(4).expect("the body is available");
    assert_eq!(store.blocks[0].rows(0), 2, "two rows at width 4");
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        2,
        "width-4 count before cut"
    );
    assert!(store.blocks[0].shape(0).has_unit(), "still a unit line");

    let cut = store.cut_last(1).expect("a valid unit boundary");
    assert_eq!(cut.clip.k, 4, "the boundary is at the prefix edge");
    assert_eq!(texts(&cut.rows), ["ef"], "the cut tail is ef");
    let tail = store.split_last(1).expect("the unit cut is valid");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (1, 1, None));
    assert_eq!(texts(&tail.rows), ["ef"], "the tail is ef");
    let clip = store.clip.expect("a boundary stands");
    assert_eq!((clip.k, clip.free, clip.owed), (4, 0, 0));
    let block = &store.blocks[0];
    assert_eq!(block.shape(0).cells(), 6, "the body keeps every cell");
    assert_eq!(line_bytes(block, 0).0, "ab中ef", "and its text");
    assert_eq!((store.arrival(), store.rows_at(4)), (1, Ok(1)));
    assert_eq!(
        scanned_toward(&mut store, 0, Toward::Newer),
        [(0, "ab中".to_string())],
        "read up to the boundary"
    );
    store.check().expect("the divided store is valid");

    assert!(store.resolve_clip(), "the prefix is written");
    assert_eq!(store.clip, None);
    let block = &store.blocks[0];
    assert_eq!(block.made, 0, "the source serial stays");
    assert_eq!(block.shape(0).cells(), 4, "the physical prefix cells");
    assert!(block.shape(0).has_unit(), "the prefix keeps its unit");
    assert_eq!(
        (block.rows(0), block.arrival(0)),
        (1, 1),
        "the prefix row and arrival"
    );
    assert_eq!(line_bytes(block, 0).0, "ab中", "the full prefix bytes");
    assert_eq!(
        store.rows_at(4).expect("the body is available"),
        1,
        "store rows"
    );
    assert_eq!(store.arrival(), 1, "store arrival");
    assert_eq!(store.lines(), 1, "store lines");
    assert_eq!(store.high(), 1, "store high");
    let mut visible_rows = Vec::new();
    let mut starts = Vec::new();
    assert_eq!(
        store
            .rows_from(0, 4)
            .expect("the body is available")
            .next_line(&mut visible_rows, &mut starts)
            .expect("the body is available"),
        Some((0, 0)),
        "one visible row"
    );
    assert_eq!(texts(&visible_rows), ["ab中"], "visible prefix");
    assert_eq!(
        scanned_toward(&mut store, 0, Toward::Newer),
        [(0, "ab中".to_string())],
        "newer scan prefix"
    );
    assert_eq!(
        scanned_toward(&mut store, 1, Toward::Older),
        [(0, "ab中".to_string())],
        "older scan prefix"
    );
    store.check().expect("the unit-cut store is valid");
}

/// Six wide signs that came in 3 rows of 5 columns, each row but the last
/// with a gap, take 6 rows of 3.
#[test]
fn a_boundary_on_a_unit_line_counts_the_rows_its_gaps_ended() {
    let rows = printed("界".repeat(6).as_bytes(), 5, 20);
    assert_eq!(texts(&rows), ["界界"; 3]);
    let mut untouched = LineStore::new(usize::MAX, 5);
    let mut store = LineStore::new(usize::MAX, 5);
    for store in [&mut untouched, &mut store] {
        store.push(&rows, 0, None);
        store.set_width(3).expect("the body is available");
        assert_eq!((store.arrival(), store.rows_at(3)), (3, Ok(6)));
    }

    // Ten cells took all 3 rows, though they would fill 2; eight took 2.
    let mut tail = Vec::new();
    for (k, owed, counted, left) in [(10, 0, 3, 5), (8, 1, 2, 4)] {
        let cut = store.split_last(1).expect("a deferrable boundary");
        assert_eq!(texts(&cut.rows), ["界"], "at {k}");
        tail = [cut.rows, tail].concat();
        let clip = store.clip.expect("a boundary stands");
        assert_eq!((clip.k, clip.free, clip.owed), (k, 0, owed));
        assert_eq!(store.arrival(), counted, "at {k}");
        assert_eq!(store.rows_at(3), Ok(left), "at {k}");
        assert_eq!(store.rows_at(5), Ok(counted), "at {k}, where it came");
        store.check().expect("the divided store is valid");
    }

    assert_eq!(
        store.return_tail(&tail, true),
        Some(Returned::Whole { number: 0 })
    );
    assert_eq!(store.clip, None);
    assert_eq!(store.arrival(), 3);
    assert_same_rows_from(&store, &untouched, 3);
    store.check().expect("the whole store is valid");
}
