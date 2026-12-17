use super::accepted::confirm_record;
use super::{assert_same_rows, cached, line_bytes, line_texts, scanned, scanned_toward};
use crate::lines::block::tests::{closed_bytes, packed_bytes, plain_headers, recorded_of};
use crate::lines::pack::{Source, Unpacked};
use crate::lines::tests::{pack_all, printed};
use crate::lines::{pack, Closed, LineStore, Toward};
use crate::record::prepare_spill;
use crate::{Finished, Reserve, Row};

#[test]
fn split_last_keeps_head_and_returns_tail_in_each_state() {
    for state in 0..3 {
        let rows = printed(b"abcdefghij", 4, 20);
        let mut store = LineStore::new(usize::MAX, 4);
        store.push(&rows, 0, Some(5));
        store.blocks[0].close();
        match state {
            0 => {}
            1 => pack_all(&mut store),
            _ => confirm_record(&mut store),
        }
        assert_eq!(store.blocks[0].rows(0), 3);
        let tail = store.split_last(1).expect("a valid item boundary");
        assert_eq!(tail.number, 1);
        assert_eq!(tail.rows.len(), 1);
        assert!(tail.arrival.is_none());
        assert_eq!(store.blocks.len(), 1);
        assert_eq!(store.blocks[0].made, 1);
        assert_eq!(store.blocks[0].number(0), 0);
        assert_eq!(store.blocks[0].shape(0).cells(), 8);
        assert_eq!(store.blocks[0].rows(0), 2);
        assert_eq!(store.blocks[0].arrival(0), 2);
        assert_eq!(store.rows_at(4), 2);
        assert_eq!(store.arrival(), 2);
        assert_eq!(store.lines(), 1);
        assert_eq!(store.high(), 1);
        store.check().expect("split store invariants");
    }
}

#[test]
fn split_last_keeps_the_remainder_before_the_new_prefix() {
    for state in 0..3 {
        let first = printed(b"ab", 4, 20);
        let long = printed(b"abcdefghij", 4, 20);
        let mut store = LineStore::new(usize::MAX, 4);
        store.push(&first, 0, Some(2));
        store.push(&long, 1, Some(5));
        store.blocks[0].close();
        match state {
            0 => {}
            1 => pack_all(&mut store),
            _ => confirm_record(&mut store),
        }
        let tail = store.split_last(1).expect("a valid item boundary");
        assert_eq!(tail.number, 2);
        assert_eq!(tail.rows.len(), 1);
        assert!(tail.arrival.is_none());
        assert_eq!(store.blocks.len(), 2);
        assert_eq!(store.blocks[0].made, 0);
        assert_eq!((store.blocks[0].front, store.blocks[0].end), (0, 1));
        assert_eq!(store.blocks[1].made, 1);
        assert_eq!(store.blocks[1].number(0), 1);
        assert_eq!(store.blocks[1].shape(0).cells(), 8);
        assert_eq!(store.rows_at(4), 3);
        assert_eq!(store.arrival(), 4);
        assert_eq!(store.lines(), 2);
        assert_eq!(store.high(), 2);
        store.check().expect("split store invariants");
    }
}

#[test]
fn split_last_splits_open_blocks_and_leaves_invalid_boundaries_to_pull() {
    let rows = printed(b"abcdefghij", 4, 20);
    let mut open = LineStore::new(usize::MAX, 4);
    open.push(&rows, 0, Some(5));
    let tail = open.split_last(1).expect("a valid open item boundary");
    assert_eq!(tail.number, 1);
    assert_eq!(tail.rows.len(), 1);
    assert!(tail.arrival.is_none());
    assert_eq!(open.blocks.len(), 1);
    assert_eq!(open.blocks[0].made, 0);
    assert_eq!(open.blocks[0].number(0), 0);
    assert_eq!(open.blocks[0].shape(0).cells(), 8);
    assert_eq!((open.blocks[0].front, open.blocks[0].end), (0, 1));
    assert_eq!(open.blocks[0].rows(0), 2);
    assert_eq!(open.blocks[0].arrival(0), 2);
    assert_eq!(open.rows_at(4), 2);
    assert_eq!(open.arrival(), 2);
    assert_eq!(open.lines(), 1);
    assert_eq!(open.high(), 1);
    open.check().expect("split open store invariants");

    let rows = printed("a中b".as_bytes(), 6, 20);
    let mut invalid = LineStore::new(usize::MAX, 1);
    invalid.push(&rows, 0, Some(1));
    invalid.blocks[0].close();
    assert_eq!(invalid.blocks[0].rows(0), 4);
    assert!(invalid.split_last(2).is_none());
    assert_eq!(invalid.blocks[0].len(), 1);
    assert_eq!(invalid.blocks[0].rows(0), 4);
    assert_eq!(invalid.lines(), 1);
    assert_eq!(invalid.rows_at(1), 4);
    invalid.check().expect("invalid store invariants");
    let pulled = invalid.pull().expect("the ordinary whole pull");
    assert_eq!(pulled.number, 0);
    assert_eq!(pulled.rows.len(), 4);
    assert_eq!(pulled.arrival, Some(1));
    assert!(invalid.blocks.is_empty());
    invalid.check().expect("pulled store invariants");
}

const SPILL: Reserve = Reserve {
    session: 41,
    generation: 42,
    id: 43,
};

fn pair_store(arrival: u32, state: usize) -> LineStore {
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&printed(b"ab", 4, 20), 0, Some(1));
    store.push(&printed(b"abcdefghij", 4, 20), 1, Some(arrival));
    match state {
        0 => {}
        1 => store.blocks[0].close(),
        2 => {
            store.blocks[0].close();
            pack_all(&mut store);
        }
        _ => {
            store.blocks[0].close();
            confirm_record(&mut store);
        }
    }
    store
}

fn two_line_store() -> LineStore {
    pair_store(5, 1)
}

fn assert_live_remainder(store: &LineStore, old_made: u64) {
    assert_eq!(store.blocks.len(), 2);
    let source = &store.blocks[0];
    assert_eq!(source.made, old_made);
    assert_eq!((source.front, source.end), (0, 1));
    assert_eq!((source.rows(0), source.arrival(0)), (1, 1));
    let head = &store.blocks[1];
    assert_eq!(head.made, old_made + 1);
    assert_eq!(head.base, 1);
    assert_eq!(head.number(0), 1);
    assert_eq!((head.front, head.end), (0, 1));
    assert_eq!(head.shape(0).cells(), 8);
    assert_eq!((head.rows(0), head.arrival(0)), (2, 2));
    assert!(closed_bytes(head).is_none());
    assert!(packed_bytes(head).is_none());
    assert_eq!(store.rows_at(4), 3);
    assert_eq!(store.arrival(), 3);
    assert_eq!(store.lines(), 2);
    assert_eq!(store.high(), 2);
}

fn assert_lost_source_head(store: &LineStore, line: u64, made: u64) {
    assert_eq!(store.blocks.len(), 1);
    let head = &store.blocks[0];
    assert_eq!(head.made, made);
    assert_eq!(head.base, line);
    assert_eq!(head.number(0), line);
    assert_eq!((head.front, head.end), (0, 1));
    assert_eq!(head.shape(0).cells(), 8);
    assert_eq!((head.rows(0), head.arrival(0)), (2, 2));
    assert!(plain_headers(head).is_some());
    assert!(closed_bytes(head).is_none());
    assert!(packed_bytes(head).is_none());
    assert_eq!(store.first(), Some(line));
    assert_eq!(store.lines(), 1);
    assert_eq!(store.high(), line + 1);
    assert!(!store.holds(line + 1));
    assert_eq!(store.rows_at(4), 2);
    assert_eq!(store.arrival(), 2);
}

#[test]
fn deferred_plain_prefix_reads_and_resolves_with_a_neighbor_in_each_state() {
    let row_texts = |rows: &[Row]| -> Vec<String> {
        rows.iter()
            .map(|row| {
                row.cells()
                    .iter()
                    .filter_map(|cell| cell.ascii())
                    .map(char::from)
                    .collect()
            })
            .collect()
    };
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
        store.count(3);
        let made = store.blocks[0].made;
        let full = line_bytes(&store.blocks[0], 1);
        assert_eq!(full.0, "abcdefghij", "state {state}: full source");
        assert_eq!(store.blocks[0].shape(1).cells(), 10, "state {state}");
        let counted = store
            .blocks
            .front()
            .and_then(|block| block.other.as_ref())
            .expect("Counted before split");
        assert_eq!(
            (counted.width, counted.front, counted.end, counted.rows),
            (3, 0, 2, 5),
            "state {state}: Counted before split"
        );
        assert_eq!(store.rows_at(3), 5, "state {state}");

        let tail = store.split_last(1).expect("a deferrable boundary");
        assert_eq!(
            (tail.number, tail.rows.len(), tail.arrival),
            (2, 1, None),
            "state {state}: tail"
        );
        assert_eq!(row_texts(&tail.rows), ["ij"], "state {state}: tail text");

        assert_eq!(store.blocks.len(), 1, "state {state}: deferred source");
        let block = &store.blocks[0];
        assert!(block.other.is_none(), "state {state}: Counted reset");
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
        assert_eq!(store.rows_at(4), 3, "state {state}: rows at 4");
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
                store.rows_at(*width),
                1 + rows_want,
                "state {state} width {width}: rows_at"
            );
            assert_eq!(
                store.index_of(1, 0, *width),
                1,
                "state {state} width {width}: index_of"
            );
            let mut rows = Vec::new();
            let mut starts = Vec::new();
            assert_eq!(
                store.rows_from(1, *width).next_line(&mut rows, &mut starts),
                Some((1, 0)),
                "state {state} width {width}: rows_from"
            );
            assert_eq!(
                row_texts(&rows),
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
                store.count(*width);
                let counted = store
                    .blocks
                    .front()
                    .and_then(|block| block.other.as_ref())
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
                    store.rows_at(*width),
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
        assert_eq!(store.rows_at(4), 3, "state {state}: original rows_at");
        store.check().expect("the deferred store is valid");
    }

    for state in 0..4 {
        for action in 0..3 {
            let mut store = pair_store(2, state);
            store.count(3);
            let tail = store.split_last(1).expect("a deferrable boundary");
            assert_eq!((tail.number, tail.rows.len()), (2, 1));
            match action {
                0 => {
                    store.set_width(3);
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
                    assert_eq!(store.rows_at(3), 4, "state {state}: set_width rows");
                    assert_eq!(store.arrival(), 3, "state {state}: set_width arrival");
                    store.set_width(4);
                    let (at, index) = line_pos(&store, 1);
                    assert_eq!(
                        store.blocks[at].shape(index).cells(),
                        8,
                        "state {state}: prefix stays after returning"
                    );
                    assert_eq!(store.rows_at(4), 3, "state {state}: returned rows");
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
                        row_texts(&pulled.rows),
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
fn pending_pack_job_on_live_remainder_keeps_head_and_neighbor_lines() {
    let mut store = two_line_store();
    let old_made = store.blocks[0].made;
    let job = store.take_pack_job().expect("the closed source is offered");
    let tail = store.split_last(1).expect("a valid item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_live_remainder(&store, old_made);
    assert!(closed_bytes(&store.blocks[0]).is_some());
    store.check().expect("the split store is valid");

    store.install(pack(&job));
    assert_live_remainder(&store, old_made);
    assert!(packed_bytes(&store.blocks[0]).is_some());
    assert!(!cached(&store), "installation leaves the cache empty");
    assert_eq!(
        scanned(&mut store),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())]
    );
    store.check().expect("the packed split store is valid");
}

#[test]
fn pending_spill_job_on_live_remainder_is_accepted_without_expanding_the_source() {
    let mut store = two_line_store();
    pack_all(&mut store);
    let old_made = store.blocks[0].made;
    let job = store
        .take_spill_job(SPILL, 0)
        .expect("the packed source is offered");
    let receipt = prepare_spill(&job).expect("prepared spill").confirm();
    let tail = store.split_last(1).expect("a valid item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (2, 1, None));
    assert_live_remainder(&store, old_made);
    assert!(
        cached(&store),
        "the split read the live source through the cache"
    );
    store.check().expect("the split store is valid");

    assert_eq!(store.finish_spill(receipt), Finished::Accepted);
    assert!(recorded_of(&store.blocks[0]).is_some());
    assert_live_remainder(&store, old_made);
    assert!(
        cached(&store),
        "recording kept the live source in the cache"
    );
    assert_eq!(
        scanned(&mut store),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())]
    );
    store.check().expect("the recorded split store is valid");
}

#[test]
fn pack_job_after_last_held_source_line_leaves_the_new_head_unchanged() {
    let mut store = LineStore::new(usize::MAX, 4);
    store.push(&printed(b"abcdefghij", 4, 20), 0, Some(5));
    store.blocks[0].close();
    let old_made = store.blocks[0].made;
    let job = store.take_pack_job().expect("the closed source is offered");
    let packed = pack(&job);
    let tail = store.split_last(1).expect("a valid item boundary");
    assert_eq!((tail.number, tail.rows.len(), tail.arrival), (1, 1, None));
    let made = store.blocks[0].made;
    assert_ne!(made, old_made);
    assert_lost_source_head(&store, 0, made);
    assert!(matches!(
        store
            .cache
            .peek(old_made, Source::Packed(packed.bytes.as_ref())),
        Unpacked::Owned(_)
    ));
    store.check().expect("the split store is valid");

    store.install(packed);
    assert_lost_source_head(&store, 0, made);
    assert_eq!(scanned(&mut store), [(0, "abcdefgh".to_string())]);
    store.check().expect("the unchanged split store is valid");
}

#[test]
fn late_spill_after_last_held_source_line_is_stale_and_leaves_the_new_head() {
    for front in [0, 1] {
        let tall = printed(b"abcdefghij", 4, 20);
        let mut store = LineStore::new(usize::MAX, 4);
        if front == 0 {
            store.push(&tall, 0, Some(5));
        } else {
            store.push(&printed(b"ab", 4, 20), 0, Some(1));
            store.push(&tall, 1, Some(5));
        }
        store.blocks[0].close();
        pack_all(&mut store);
        if front > 0 {
            store.set_limit(5);
            assert_eq!(store.fit(0), 0);
            assert_eq!((store.blocks[0].front, store.blocks[0].end), (1, 2));
        }
        let old_made = store.blocks[0].made;
        let job = store
            .take_spill_job(SPILL, 0)
            .expect("the packed source is offered");
        let receipt = prepare_spill(&job).expect("prepared spill").confirm();
        let tail = store.split_last(1).expect("a valid item boundary");
        assert_eq!(
            (tail.number, tail.rows.len(), tail.arrival),
            (front as u64 + 1, 1, None)
        );
        let made = store.blocks[0].made;
        assert_ne!(made, old_made);
        assert_lost_source_head(&store, front as u64, made);
        assert!(matches!(
            store.cache.peek(old_made, Source::Packed(job.bytes())),
            Unpacked::Owned(_)
        ));
        store.check().expect("the split store is valid");

        assert_eq!(store.finish_spill(receipt), Finished::Stale);
        assert!(store.spill.is_none());
        assert_lost_source_head(&store, front as u64, made);
        assert!(matches!(
            store.cache.peek(old_made, Source::Packed(job.bytes())),
            Unpacked::Owned(_)
        ));
        assert_eq!(
            scanned(&mut store),
            [(front as u64, "abcdefgh".to_string())]
        );
        store.check().expect("the stale split store is valid");
    }
}

#[test]
fn cut_last_reads_without_changing_the_store_and_refuses_a_unit_cut() {
    let snapshot = |store: &LineStore, width: usize| {
        (
            plain_headers(&store.blocks[0])
                .expect("plain headers")
                .to_vec(),
            (store.blocks[0].front, store.blocks[0].end),
            store.blocks[0].made,
            store.blocks[0].counted(3),
            store.first(),
            store.high(),
            store.rows_at(width),
            store.arrival(),
            store.lines(),
            line_texts(store, width),
        )
    };
    let body = |store: &LineStore, index: usize| -> Vec<u8> {
        match store.blocks[0].source() {
            Source::Builder(builder) => {
                let view = builder.view();
                let line = view.line(index);
                let palette = view.palette();
                let mut bytes = Vec::new();
                bytes.extend_from_slice(line.text.as_bytes());
                bytes.extend_from_slice(line.runs);
                bytes.extend_from_slice(line.layout);
                bytes.extend_from_slice(palette.offsets);
                bytes.extend_from_slice(palette.bytes);
                bytes
            }
            Source::Closed(bytes) => bytes.to_vec(),
            _ => panic!("an open or closed source"),
        }
    };
    let tail_text = |rows: &[Row]| -> String {
        rows.iter()
            .flat_map(|row| row.cells())
            .filter_map(|cell| cell.ascii())
            .map(char::from)
            .collect()
    };
    let open = || {
        let mut store = LineStore::new(usize::MAX, 4);
        store.push(&printed(b"abcdefghij", 4, 20), 0, Some(5));
        store
    };

    for (kind, mut store, line, index, expected) in [
        (
            "open",
            open(),
            0u64,
            0usize,
            vec![(0, "abcdefghij".to_string())],
        ),
        (
            "closed",
            two_line_store(),
            1,
            1,
            vec![(0, "ab".to_string()), (1, "abcdefghij".to_string())],
        ),
    ] {
        store.count(3);
        assert!(
            store.blocks[0].counted(3).is_some(),
            "{kind}: the other-width count is filled"
        );
        store.check().expect("the store is valid before cut_last");
        assert_eq!(
            line_texts(&store, 4),
            expected,
            "{kind}: full line before cut"
        );
        let before = snapshot(&store, 4);
        let before_bytes = body(&store, index);

        let cut = store
            .cut_last(1)
            .expect("a valid item boundary before mutation");
        assert_eq!(cut.number, line, "{kind}: the original L is returned");
        assert_eq!(cut.k, 8, "{kind}: k is the independent cell boundary");
        assert_eq!(cut.rows.len(), 1, "{kind}: the tail is one row");
        assert_eq!(tail_text(&cut.rows), "ij", "{kind}: the tail text");
        assert_eq!(snapshot(&store, 4), before, "{kind}: cut_last only reads");
        assert_eq!(body(&store, index), before_bytes, "{kind}: body bytes stay");
        store.check().expect("cut_last leaves the store valid");

        let mut split_store = if kind == "open" {
            open()
        } else {
            two_line_store()
        };
        let split = split_store
            .split_last(1)
            .expect("split_last accepts the same cut");
        assert_eq!(split.number, cut.number + 1, "{kind}: split tail number");
        assert_eq!(split.arrival, None, "{kind}: split tail has no arrival");
        assert_eq!(tail_text(&split.rows), "ij", "{kind}: split tail text");
        assert_same_rows(
            &split.rows,
            &cut.rows,
            &format!("{kind}: cut tail matches split_last"),
        );
        split_store.check().expect("the split store is valid");
    }

    let rows = printed("a中b".as_bytes(), 6, 20);
    let mut store = LineStore::new(usize::MAX, 1);
    store.push(&rows, 0, Some(1));
    store.count(3);
    let expected = line_texts(&store, 1);
    let before = snapshot(&store, 1);
    let before_bytes = body(&store, 0);
    assert!(
        store.cut_last(2).is_none(),
        "a boundary inside the wide unit is refused"
    );
    assert_eq!(snapshot(&store, 1), before, "a refused cut only reads");
    assert_eq!(
        body(&store, 0),
        before_bytes,
        "a refused cut keeps body bytes"
    );
    assert_eq!(line_texts(&store, 1), expected);
    store
        .check()
        .expect("the refused cut leaves the open store valid");
}
