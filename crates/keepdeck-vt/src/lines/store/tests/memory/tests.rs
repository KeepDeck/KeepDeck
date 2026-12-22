use std::collections::BTreeSet;

use super::super::accepted::{confirm_record, reference_store};
use crate::lines::block::tests::{block_memory, memory_sizes};
use crate::lines::block::BlockView;
use crate::lines::pack::{pack, unpack_count};
use crate::lines::tests::{pack_all, printed};
use crate::lines::{Closed, LineStore, BLOCK_LINES};
use crate::record::prepare_spill;
use crate::{Cell, Finished, Reserve, Row};

const COLS: usize = 120;
const ROWS: usize = 40;
const KEEP: usize = 512;

fn row_for(number: u64) -> Row {
    let text = format!("ROW-{number:07}");
    let mut cells: Vec<Cell> = text
        .chars()
        .map(|ch| Cell::default().holding(std::iter::once(ch)))
        .collect();
    cells.resize(COLS, Cell::default());
    Row::of(cells, false)
}

fn build_store(target: usize) -> (LineStore, usize) {
    let mut store = LineStore::new(usize::MAX, COLS);
    for number in 0..target {
        let number = u64::try_from(number).expect("line number fits");
        store.push(&[row_for(number)], number, None);
    }
    assert_eq!(store.lines(), target);
    pack_all(&mut store);
    let mut accepted = 0;
    let mut next_id = 1;
    loop {
        let reserve = Reserve {
            session: 1,
            generation: 1,
            id: next_id,
        };
        let Some(job) = store.take_spill_job(reserve, KEEP) else {
            break;
        };
        next_id += 1;
        let prepared = prepare_spill(&job).expect("spill data prepares");
        let receipt = prepared.confirm();
        drop(job);
        assert_eq!(store.finish_spill(receipt), Finished::Accepted);
        accepted += 1;
    }
    (store, accepted)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Accounting {
    hashes: usize,
    arrival: usize,
    index_inline: usize,
    index_headers: usize,
    slots: usize,
    slots_spare: usize,
    held_lines: usize,
    packed_inline: usize,
    packed_bytes: usize,
    packed_headers: usize,
    plain_headers: usize,
    plain_headers_spare: usize,
    plain_bodies: usize,
    builder_box: usize,
    builder_buffers: usize,
    builder_spare: usize,
    cache: usize,
    total: usize,
    blocks_len: usize,
    blocks_capacity: usize,
    records: usize,
    fragments: usize,
    plain_blocks: usize,
}

impl Accounting {
    fn cold(&self) -> usize {
        self.hashes + self.arrival + self.index_inline + self.index_headers + self.slots
    }

    fn releasable(&self) -> usize {
        self.held_lines + self.packed_inline + self.packed_bytes + self.packed_headers
    }

    fn plain_tail(&self) -> usize {
        self.plain_headers + self.plain_bodies + self.builder_box + self.builder_buffers
    }
}

fn account(store: &LineStore) -> Accounting {
    assert!(
        store.pending.is_none(),
        "accounting expects no pending state"
    );
    let sizes = memory_sizes();
    let block_size = sizes.block;
    let capacity = store.blocks.capacity();
    let mut acc = Accounting {
        slots: capacity * block_size,
        slots_spare: (capacity - store.blocks.len()) * block_size,
        blocks_len: store.blocks.len(),
        blocks_capacity: capacity,
        ..Accounting::default()
    };
    let mut indexes = BTreeSet::new();
    let mut recorded_packed = BTreeSet::new();
    let mut plain_packed = BTreeSet::new();
    for block in &store.blocks {
        let memory = block_memory(block);
        if let Some(ptr) = memory.index_ptr {
            if indexes.insert(ptr) {
                acc.records += 1;
                acc.index_inline += memory.index_inline;
                acc.index_headers += memory.index_header;
                acc.hashes += memory.hashes;
                acc.arrival += memory.arrival;
            }
        }
        if memory.recorded {
            acc.fragments += 1;
            acc.held_lines += memory.held_lines;
            if let Some(ptr) = memory.packed_ptr {
                if recorded_packed.insert(ptr) {
                    acc.packed_inline += memory.packed_inline;
                    acc.packed_headers += memory.packed_header;
                    acc.packed_bytes += memory.packed_bytes;
                }
            }
        } else {
            acc.plain_blocks += 1;
            acc.plain_headers += memory.plain_headers;
            acc.plain_headers_spare += memory.plain_headers_spare;
            acc.plain_bodies += memory.plain_body;
            if let Some(ptr) = memory.plain_packed_ptr {
                if plain_packed.insert(ptr) {
                    acc.plain_bodies += memory.plain_packed_header
                        + memory.plain_packed_inline
                        + memory.plain_packed_bytes;
                }
            }
            acc.builder_box += memory.builder_box;
            acc.builder_buffers += memory.builder_buffers;
            acc.builder_spare += memory.builder_spare;
        }
    }
    acc.cache = 0;
    acc.total = acc.cold() + acc.releasable() + acc.plain_tail() + acc.cache;
    acc
}

fn print_accounting(label: &str, acc: &Accounting) {
    println!(
        "{label}: cold={} (after future content release) [hashes={} arrival={} index={} arc_headers={} slots={} (spare={} nested, not added again)]",
        acc.cold(),
        acc.hashes,
        acc.arrival,
        acc.index_inline,
        acc.index_headers,
        acc.slots,
        acc.slots_spare,
    );
    println!(
        "{label}: releasable={} [held_lines={} packed={} packed_bytes={} arc_headers={}]",
        acc.releasable(),
        acc.held_lines,
        acc.packed_inline,
        acc.packed_bytes,
        acc.packed_headers,
    );
    println!(
        "{label}: plain_tail={} [headers={} (spare={}) bodies={} builder=[box={} buffers={} (spare={})]]",
        acc.plain_tail(),
        acc.plain_headers,
        acc.plain_headers_spare,
        acc.plain_bodies,
        acc.builder_box,
        acc.builder_buffers,
        acc.builder_spare,
    );
    println!(
        "{label}: cache={} total={} blocks={} (capacity={}) records={} fragments={} plain_blocks={}",
        acc.cache,
        acc.total,
        acc.blocks_len,
        acc.blocks_capacity,
        acc.records,
        acc.fragments,
        acc.plain_blocks,
    );
}

/// How long the text of [`text_for`] is.
const TEXT_LEN: usize = 70;

/// What line `number` says, like a line of a compiler's output and like no
/// other line.
fn text_for(number: u64) -> String {
    let (module, file, at) = (number % 40, number * 7 % 1_000, number * 37 % 10_000);
    let value = number.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 20;
    let text = format!(
        "{number:04} src/module_{module:02}/file_{file:03}.rs:{at:04}: unused variable value_{value:011x}"
    );
    assert_eq!(text.len(), TEXT_LEN);
    text
}

/// An address of `len` bytes for line `number` alone: its number, then letters
/// that packing hardly shrinks, as of a signed link.
fn address_for(number: u64, len: usize) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut address = format!("https://example.com/{number:04}/");
    let mut seed = (number + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    while address.len() < len {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        address.push(char::from(LETTERS[(seed >> 58) as usize]));
    }
    address
}

/// What the first block takes, closed by its own rule and then packed, when
/// its lines have no link, and when each has a link of its own. A measure to
/// read: no size is asserted.
#[test]
#[ignore = "prints the sizes of a block with links: run with --nocapture"]
fn block_size_with_a_link_on_each_line() {
    for link in [None, Some(100), Some(2_048)] {
        let mut store = LineStore::new(usize::MAX, COLS);
        let mut addresses = BTreeSet::new();
        for number in 0..BLOCK_LINES as u64 {
            assert!(store.take_pack_job().is_none(), "closed by {number} lines");
            let text = text_for(number);
            let bytes = match link {
                None => text,
                Some(len) => {
                    let address = address_for(number, len);
                    format!("\x1b]8;;{address}\x1b\\{text}\x1b]8;;\x1b\\")
                }
            };
            let rows = printed(bytes.as_bytes(), COLS, COLS);
            assert_eq!(rows.len(), 1);
            for cell in &rows[0].cells()[..TEXT_LEN] {
                assert_eq!(cell.hyperlink().map(str::len), link);
            }
            addresses.extend(rows[0].cells()[0].hyperlink().map(str::to_owned));
            store.push(&rows, number, None);
        }
        let job = store.take_pack_job().expect("closed by its last line");
        assert_eq!((store.lines(), store.blocks.len()), (BLOCK_LINES, 1));

        let view = BlockView::of(&job.body);
        let mut visible = 0;
        for number in 0..BLOCK_LINES {
            let text = view.line(number).text;
            assert_eq!(text, text_for(number as u64));
            visible += text.len();
        }
        if link.is_some() {
            assert_eq!(addresses.len(), BLOCK_LINES, "no two addresses the same");
            let styles = view.palette().offsets.len() / 4;
            assert_eq!(styles, BLOCK_LINES, "each address in the block");
        }

        let packed = pack(&job);
        let packed_len = packed.bytes.len();
        assert!(store.install(packed).is_some(), "the block takes it");
        println!(
            "block link={} lines={BLOCK_LINES} text={visible} raw={} packed={packed_len}",
            link.unwrap_or(0),
            job.body.len(),
        );
    }
}

#[test]
#[ignore]
fn history_memory_breakdown() {
    let sizes = memory_sizes();
    println!(
        "sizes: LineHeader={} Block={} HeldLine={} Index={} Recorded={}",
        sizes.line_header, sizes.block, sizes.held_line, sizes.index, sizes.recorded
    );
    let unpacks_before = unpack_count();
    for (target, bench_a_minus_e, accepted_expected, cold_budget) in [
        (100_000usize, 2_970_327usize, 388usize, 1_000_000usize),
        (1_000_000usize, 29_455_297usize, 3904usize, 10_000_000usize),
    ] {
        let (first, accepted_first) = build_store(target);
        assert_eq!(first.lines(), target);
        assert_eq!(
            first
                .blocks
                .iter()
                .map(|block| block.end - block.front)
                .sum::<usize>(),
            target,
            "the held ranges cover the whole input"
        );
        assert_eq!(accepted_first, accepted_expected);
        let accounting_first = account(&first);
        assert_eq!(first.lines(), target);
        print_accounting(&format!("N={target} A"), &accounting_first);
        let cold_per_line = accounting_first.cold() as f64 / target as f64;
        println!(
            "N={target} cold per line after future release: {cold_per_line:.5} B/line (threshold 10 B/line)"
        );
        let remainder = i128::try_from(bench_a_minus_e).expect("bench bytes fit")
            - i128::try_from(accounting_first.total).expect("accounted bytes fit");
        println!(
            "N={target} reconcile: categories={} bench A-E={bench_a_minus_e} remainder={remainder} B (unattributed)",
            accounting_first.total
        );
        assert!(
            accounting_first.cold() <= cold_budget,
            "cold part after future release {} exceeds budget {cold_budget} for {target} lines",
            accounting_first.cold()
        );
        assert_eq!(accounting_first.records, accepted_expected);
        assert_eq!(accounting_first.fragments, accepted_expected);
        assert_eq!(accounting_first.blocks_len, target.div_ceil(256));

        let (second, accepted_second) = build_store(target);
        assert_eq!(second.lines(), target);
        let accounting_second = account(&second);
        assert_eq!(accepted_first, accepted_second);
        assert_eq!(
            accounting_first, accounting_second,
            "two equivalent LineStore runs agree for {target} lines"
        );
    }
    assert_eq!(unpack_count(), unpacks_before, "the cache stayed empty");

    for target in [100_000usize, 1_000_000] {
        for k in [2usize, 4] {
            let (mut store, accepted) = build_store(target);
            assert_eq!(store.lines(), target);
            assert_eq!(accepted, if target == 100_000 { 388 } else { 3904 });
            let before = account(&store);
            let n = store.lines();
            store.set_aside(u64::try_from(n).expect("line count fits"));
            let ranges: &[(usize, usize)] = match k {
                2 => &[(10, 21), (30, 41)],
                4 => &[(10, 21), (30, 41), (50, 61), (70, 81)],
                _ => unreachable!("k is 2 or 4"),
            };
            let mut incoming = 0u64;
            for block in 0..accepted {
                let base = u64::try_from(block * 256).expect("base fits");
                for &(from, to) in ranges {
                    for offset in from..to {
                        let line = base + u64::try_from(offset).expect("offset fits");
                        store.push(
                            &[row_for(line)],
                            u64::try_from(n).expect("line count fits") + incoming,
                            None,
                        );
                        incoming += 1;
                    }
                }
            }
            assert_eq!(
                usize::try_from(incoming).expect("incoming fits"),
                accepted * k * 11
            );
            assert_eq!(
                store.close_frame(ROWS),
                Closed::Matched {
                    next: u64::try_from(n).expect("line count fits"),
                    changed: Vec::new(),
                }
            );
            let after = account(&store);
            let mut held_sum = 0usize;
            let mut fragment_index = 0usize;
            for block in 0..accepted {
                let base = u64::try_from(block * 256).expect("base fits");
                for &(from, to) in ranges {
                    let fragment = &store.blocks[fragment_index];
                    assert_eq!(fragment.base, base, "fragment record base");
                    assert_eq!(
                        (fragment.front, fragment.end),
                        (from, to),
                        "fragment held range"
                    );
                    assert_eq!(
                        fragment.number(fragment.front),
                        base + u64::try_from(from).expect("offset fits")
                    );
                    assert_eq!(
                        fragment.number(fragment.end - 1),
                        base + u64::try_from(to - 1).expect("offset fits")
                    );
                    held_sum += fragment.end - fragment.front;
                    fragment_index += 1;
                }
            }
            assert_eq!(fragment_index, accepted * k);
            assert_eq!(store.blocks.len(), accepted * k);
            assert_eq!(held_sum, accepted * k * 11);
            assert_eq!(store.lines(), held_sum);
            assert_eq!(after.fragments, accepted * k);
            assert_eq!(after.records, accepted);
            assert_eq!(after.plain_blocks, 0);
            store.check().expect("the split store is valid");

            let block_size = memory_sizes().block;
            let block_size_i = i128::try_from(block_size).expect("block size fits");
            let used_delta =
                i128::try_from(after.fragments - before.fragments).expect("delta fits");
            let used_slot_growth = used_delta * block_size_i;
            let per_record = i128::try_from(k - 1).expect("k fits") * block_size_i;
            let accepted_i = i128::try_from(accepted).expect("accepted fits");
            assert_eq!(
                used_delta,
                accepted_i * i128::try_from(k - 1).expect("k fits")
            );
            assert_eq!(used_slot_growth, accepted_i * per_record);
            let whole_len_delta = i128::try_from(after.blocks_len).expect("len fits")
                - i128::try_from(before.blocks_len).expect("len fits");
            let whole_slot_growth = whole_len_delta * block_size_i;
            let capacity_delta = i128::try_from(after.blocks_capacity).expect("cap fits")
                - i128::try_from(before.blocks_capacity).expect("cap fits");
            let capacity_delta_bytes = capacity_delta * block_size_i;
            let spare_delta = i128::try_from(after.slots_spare).expect("spare fits")
                - i128::try_from(before.slots_spare).expect("spare fits");
            let cold_delta = i128::try_from(after.cold()).expect("cold fits")
                - i128::try_from(before.cold()).expect("cold fits");
            let index_before = before.cold() - before.slots;
            let index_after = after.cold() - after.slots;
            assert_eq!(index_before, index_after, "shared index data is unchanged");
            println!(
                "ED3 N={target} k={k}: fragments={} shared_records={} lines_remaining={} (same 1713 line count), records={}",
                after.fragments,
                after.records,
                store.lines(),
                accepted
            );
            println!(
                "  cold={} B = index_data={} B (unchanged; includes all 256 rows/record, removed rows stay in numerator) + slots={} B; cold_per_remaining_line={:.5} B/line (threshold not applied to original N); cold_delta_vs_original_index={} B",
                after.cold(),
                index_after,
                after.slots,
                after.cold() as f64 / store.lines() as f64,
                cold_delta,
            );
            println!(
                "  slots before: len={} cap={} bytes={} spare={} | after: len={} cap={} bytes={} spare={}",
                before.blocks_len,
                before.blocks_capacity,
                before.slots,
                before.slots_spare,
                after.blocks_len,
                after.blocks_capacity,
                after.slots,
                after.slots_spare
            );
            println!(
                "  slot growth: fragments_delta={} x F={block_size} = {used_slot_growth} B (expected (k-1)*F={per_record} per record x {accepted}={}); whole_blocks_delta={whole_len_delta} x F = {whole_slot_growth} B (Plain tail {} dropped); deque_capacity_delta={capacity_delta} slots = {capacity_delta_bytes} B; spare_delta={spare_delta} B (nested, not added again)",
                used_delta,
                accepted_i * per_record,
                before.plain_blocks,
            );
            println!(
                "  releasable after split={} (HeldLine={}, packed={}, bytes={}, headers={})",
                after.releasable(),
                after.held_lines,
                after.packed_inline,
                after.packed_bytes,
                after.packed_headers,
            );
        }
    }

    let mut trimmed = reference_store();
    confirm_record(&mut trimmed);
    trimmed.set_limit(509);
    assert_eq!(trimmed.fit(0), 0);
    assert_eq!(trimmed.lines(), 254);
    let block = &trimmed.blocks[0];
    assert_eq!((block.front, block.end), (2, 256));
    let trimmed_accounting = account(&trimmed);
    assert_eq!(trimmed_accounting.records, 1);
    assert_eq!(trimmed_accounting.hashes, 256 * 8);
    assert_eq!(trimmed_accounting.arrival, 256);
    let index_cold = trimmed_accounting.index_inline
        + trimmed_accounting.index_headers
        + trimmed_accounting.hashes
        + trimmed_accounting.arrival;
    println!(
        "trimmed record: front=2 end=256 held={} index_cold={} B (all 256 index rows kept: hashes={} arrival={} index={} arc_headers={}), per held line: index={:.2} B cold={:.2} B (full 256 denominator would give {:.2} B)",
        trimmed.lines(),
        index_cold,
        trimmed_accounting.hashes,
        trimmed_accounting.arrival,
        trimmed_accounting.index_inline,
        trimmed_accounting.index_headers,
        index_cold as f64 / trimmed.lines() as f64,
        trimmed_accounting.cold() as f64 / trimmed.lines() as f64,
        trimmed_accounting.cold() as f64 / 256.0,
    );

    let mut ones = LineStore::new(usize::MAX, 2);
    for number in 0..256 {
        let text = format!("{number:03}abcde");
        let rows = printed(text.as_bytes(), 2, 20);
        ones.push(&rows, number, Some(1));
    }
    confirm_record(&mut ones);
    let ones_accounting = account(&ones);
    assert_eq!(ones_accounting.records, 1);
    assert_eq!(ones_accounting.arrival, 0);
    println!(
        "arrival payload: arrival=1 -> {} B (Ones); reference 1 arrival=2 -> {} B (Small)",
        ones_accounting.arrival, trimmed_accounting.arrival
    );
}
