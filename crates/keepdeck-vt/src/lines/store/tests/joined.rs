use std::ops::ControlFlow;

use super::super::ScanStop;
use super::{line_bytes, line_texts, pair_store, scanned_toward};
use crate::lines::pack::unpack_count;
use crate::lines::tests::{printed, texts};
use crate::lines::{LineStore, Scratch, Toward};
use crate::Row;

fn split_store(state: usize) -> (LineStore, Vec<Row>) {
    let mut store = pair_store(2, state);
    let tail = store.split_last(1).expect("a deferrable boundary");
    assert_eq!(texts(&tail.rows), ["ij"], "state {state}: tail");
    (store, tail.rows)
}

fn changed_tail() -> Vec<Row> {
    let row = printed("中d".as_bytes(), 4, 20);
    assert_eq!(row.len(), 1);
    vec![Row::of(row[0].cells().to_vec(), true)]
}

fn run_with_tail(
    store: &mut LineStore,
    from: u64,
    toward: Toward,
    tail: &[Row],
    stop_at: Option<u64>,
) -> (Vec<(u64, String)>, ControlFlow<ScanStop>) {
    let mut scratch = Scratch::default();
    let mut visited = Vec::new();
    let flow = store.scan_with_tail(
        from,
        toward,
        Some((tail, &mut scratch)),
        &mut |line, text| {
            visited.push((line.0, text.text().to_string()));
            if stop_at == Some(line.0) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        },
    );
    (visited, flow)
}

#[test]
fn scan_with_tail_joins_the_deferred_prefix_with_its_screen_tail() {
    for state in 0..4 {
        let (mut store, tail) = split_store(state);
        assert_eq!(
            scanned_toward(&mut store, 0, Toward::Newer),
            [(0, "ab".to_string()), (1, "abcdefgh".to_string())],
            "state {state}: without tail"
        );
        let (visited, flow) = run_with_tail(&mut store, 0, Toward::Newer, &tail, None);
        assert_eq!(flow, ControlFlow::Continue(()), "state {state}: flow");
        assert_eq!(
            visited,
            [(0, "ab".to_string()), (1, "abcdefghij".to_string())],
            "state {state}: with tail"
        );
        store.check().expect("the store is valid after the scan");
    }
}

#[test]
fn scan_with_tail_orders_the_joined_line_and_honors_from() {
    let (mut store, old_tail) = split_store(0);
    assert_eq!(texts(&old_tail), ["ij"]);
    let tail = changed_tail();
    assert_eq!(texts(&tail), ["中d"]);
    assert_eq!(line_bytes(&store.blocks[0], 1).0, "abcdefghij");

    let plain_newer = vec![(0, "ab".to_string()), (1, "abcdefgh".to_string())];
    let plain_older = vec![(1, "abcdefgh".to_string()), (0, "ab".to_string())];
    assert_eq!(scanned_toward(&mut store, 0, Toward::Newer), plain_newer);
    assert_eq!(
        scanned_toward(&mut store, u64::MAX, Toward::Older),
        plain_older
    );

    let full_newer = vec![(0, "ab".to_string()), (1, "abcdefgh中d".to_string())];
    let full_older = vec![(1, "abcdefgh中d".to_string()), (0, "ab".to_string())];
    let cases = [
        (0, Toward::Newer, full_newer.clone()),
        (1, Toward::Newer, vec![(1, "abcdefgh中d".to_string())]),
        (u64::MAX, Toward::Newer, Vec::new()),
        (u64::MAX, Toward::Older, full_older.clone()),
        (1, Toward::Older, full_older.clone()),
        (0, Toward::Older, vec![(0, "ab".to_string())]),
    ];

    for (from, toward, want) in cases {
        let (visited, flow) = run_with_tail(&mut store, from, toward, &tail, None);
        assert_eq!(flow, ControlFlow::Continue(()), "from {from} {toward:?}");
        assert_eq!(visited, want, "from {from} {toward:?}");
        assert!(
            !visited.iter().any(|(_, text)| text.contains("ij")),
            "from {from} {toward:?}: old end behind k is invisible"
        );
    }

    assert_eq!(scanned_toward(&mut store, 0, Toward::Newer), plain_newer);
    assert_eq!(
        scanned_toward(&mut store, u64::MAX, Toward::Older),
        plain_older
    );
    assert_eq!(
        line_texts(&store, 4),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())]
    );
    store.check().expect("the store is valid after the scans");
}

#[test]
fn scan_with_tail_stops_before_and_on_the_joined_line() {
    let (mut store, _) = split_store(0);
    let tail = changed_tail();
    let cases = [
        (Toward::Newer, 0, 0, vec![(0, "ab".to_string())]),
        (
            Toward::Newer,
            0,
            1,
            vec![(0, "ab".to_string()), (1, "abcdefgh中d".to_string())],
        ),
        (
            Toward::Older,
            u64::MAX,
            1,
            vec![(1, "abcdefgh中d".to_string())],
        ),
        (
            Toward::Older,
            u64::MAX,
            0,
            vec![(1, "abcdefgh中d".to_string()), (0, "ab".to_string())],
        ),
    ];

    for (toward, from, stop_at, want) in cases {
        let (visited, flow) = run_with_tail(&mut store, from, toward, &tail, Some(stop_at));
        assert_eq!(
            flow,
            ControlFlow::Break(ScanStop::Visitor),
            "stop {stop_at} {toward:?}"
        );
        assert_eq!(visited, want, "stop {stop_at} {toward:?}");
    }

    assert_eq!(
        scanned_toward(&mut store, 0, Toward::Newer),
        [(0, "ab".to_string()), (1, "abcdefgh".to_string())]
    );
    store.check().expect("the store is valid after the scans");
}

#[test]
fn scan_with_tail_unpacks_a_cold_packed_block_once() {
    let (mut store, tail) = split_store(2);
    let made = store.blocks[0].made;
    store.cache.forget(made);
    let before = unpack_count();
    let (visited, flow) = run_with_tail(&mut store, 0, Toward::Newer, &tail, None);
    let unpacks = unpack_count() - before;
    assert_eq!(flow, ControlFlow::Continue(()));
    assert_eq!(
        visited,
        [(0, "ab".to_string()), (1, "abcdefghij".to_string())]
    );
    assert_eq!(unpacks, 1, "a cold packed block unpacks once when visited");
    store
        .check()
        .expect("the store is valid after the cold scan");

    store.cache.forget(made);
    let before = unpack_count();
    let (visited, flow) = run_with_tail(&mut store, u64::MAX, Toward::Newer, &tail, None);
    let unpacks = unpack_count() - before;
    assert_eq!(flow, ControlFlow::Continue(()));
    assert!(visited.is_empty(), "an excluded block visits no line");
    assert_eq!(unpacks, 0, "an excluded block is not unpacked");
    store
        .check()
        .expect("the store is valid after the excluded scan");
}
