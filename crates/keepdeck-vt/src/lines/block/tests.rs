use std::alloc::Layout;
use std::mem::size_of;
use std::ops::Range;
use std::sync::Arc;

use super::super::line::{GeometryLine, LineHeader, Shape};
use super::super::pack::{PackedBody, Source};
use super::recorded::{Arrival, HeldLine, HeldLines, Index};
use super::{Block, Body, Input, Recorded};
use crate::lines::tests::printed;
use crate::lines::{pack, Reserve};
use crate::record::record_parts;
use crate::{Cell, Row};

pub(in crate::lines) fn recorded_of(block: &Block) -> Option<Recorded> {
    match &block.content {
        super::Content::Recorded { index, .. } => Some(index.recorded),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn plain_headers(block: &Block) -> Option<&[LineHeader]> {
    match &block.content {
        super::Content::Plain { headers, .. } => Some(headers),
        super::Content::Recorded { .. } => None,
    }
}

pub(in crate::lines) fn packed_bytes(block: &Block) -> Option<&[u8]> {
    match block.source() {
        Ok(Source::Packed(bytes)) => Some(bytes),
        _ => None,
    }
}

pub(in crate::lines) fn closed_bytes(block: &Block) -> Option<&[u8]> {
    match block.source() {
        Ok(Source::Closed(bytes)) => Some(bytes),
        _ => None,
    }
}

pub(in crate::lines) fn packed_owner(block: &Block) -> Option<&Arc<PackedBody>> {
    match &block.content {
        super::Content::Plain { body, .. } => match body {
            Body::Packed(packed) => Some(packed),
            _ => None,
        },
        super::Content::Recorded { held, .. } => held.packed(),
    }
}

pub(in crate::lines) fn held_lines_ptr(block: &Block) -> Option<*const u8> {
    match &block.content {
        super::Content::Recorded { held, .. } => held.lines_ptr(),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn held_start(block: &Block) -> Option<usize> {
    match &block.content {
        super::Content::Recorded { held, .. } => Some(held.start),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn held_lines_len(block: &Block) -> Option<usize> {
    match &block.content {
        super::Content::Recorded { held, .. } => held.lines_len(),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn recorded_index_ptr(block: &Block) -> Option<*const u8> {
    match &block.content {
        super::Content::Recorded { index, .. } => Some(Arc::as_ptr(index).cast::<u8>()),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn index_owners(block: &Block) -> Option<usize> {
    match &block.content {
        super::Content::Recorded { index, .. } => Some(Arc::strong_count(index)),
        super::Content::Plain { .. } => None,
    }
}

pub(in crate::lines) fn assert_recorded_arrival(block: &Block, expected: &[u32]) {
    let super::Content::Recorded { index, held } = &block.content else {
        panic!("the block has a record");
    };
    assert_eq!(block.len(), expected.len());
    assert_eq!(index.hashes.len(), expected.len());
    if let Some(len) = held.lines_len() {
        assert_eq!(len, expected.len());
    }
    let ones = expected.iter().all(|&value| value == 1);
    let small = expected.iter().all(|&value| (1..=256).contains(&value));
    let bytes = match &index.arrival {
        super::recorded::Arrival::Ones => {
            assert!(ones, "all-ones arrivals are stored as Ones");
            0
        }
        super::recorded::Arrival::Small(arrivals) => {
            assert!(
                small && !ones,
                "mixed arrivals up to 256 are stored as Small"
            );
            assert_eq!(arrivals.len(), expected.len());
            for (at, (&stored, &value)) in arrivals.iter().zip(expected).enumerate() {
                assert_eq!(u32::from(stored) + 1, value, "stored arrival at index {at}");
            }
            std::mem::size_of_val(&**arrivals)
        }
        super::recorded::Arrival::Words(arrivals) => {
            assert!(!small, "arrivals outside 1..=256 are stored as Words");
            assert_eq!(arrivals.as_ref(), expected);
            std::mem::size_of_val(&**arrivals)
        }
    };
    let expected_bytes = if ones {
        0
    } else if small {
        expected.len()
    } else {
        std::mem::size_of_val(expected)
    };
    assert_eq!(bytes, expected_bytes, "arrival payload bytes");
    for (index, &value) in expected.iter().enumerate() {
        assert_eq!(block.arrival(index), value, "arrival at index {index}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lines) struct MemorySizes {
    pub(in crate::lines) line_header: usize,
    pub(in crate::lines) block: usize,
    pub(in crate::lines) held_line: usize,
    pub(in crate::lines) index: usize,
    pub(in crate::lines) recorded: usize,
}

pub(in crate::lines) fn memory_sizes() -> MemorySizes {
    MemorySizes {
        line_header: size_of::<LineHeader>(),
        block: size_of::<Block>(),
        held_line: size_of::<HeldLine>(),
        index: size_of::<Index>(),
        recorded: size_of::<Recorded>(),
    }
}

fn arc_header<T: ?Sized>(arc: &Arc<T>) -> usize {
    let value = std::mem::size_of_val(&**arc);
    let layout = Layout::new::<[usize; 2]>()
        .extend(Layout::for_value(&**arc))
        .expect("the Arc allocation layout fits")
        .0
        .pad_to_align();
    layout.size() - value
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::lines) struct BlockMemory {
    pub(in crate::lines) recorded: bool,
    pub(in crate::lines) index_ptr: Option<usize>,
    pub(in crate::lines) index_inline: usize,
    pub(in crate::lines) index_header: usize,
    pub(in crate::lines) hashes: usize,
    pub(in crate::lines) arrival: usize,
    pub(in crate::lines) held_lines: usize,
    pub(in crate::lines) packed_ptr: Option<usize>,
    pub(in crate::lines) packed_inline: usize,
    pub(in crate::lines) packed_header: usize,
    pub(in crate::lines) packed_bytes: usize,
    pub(in crate::lines) plain_headers: usize,
    pub(in crate::lines) plain_headers_spare: usize,
    pub(in crate::lines) plain_body: usize,
    pub(in crate::lines) plain_packed_ptr: Option<usize>,
    pub(in crate::lines) plain_packed_inline: usize,
    pub(in crate::lines) plain_packed_header: usize,
    pub(in crate::lines) plain_packed_bytes: usize,
    pub(in crate::lines) builder_box: usize,
    pub(in crate::lines) builder_buffers: usize,
    pub(in crate::lines) builder_spare: usize,
}

pub(in crate::lines) fn block_memory(block: &Block) -> BlockMemory {
    let mut out = BlockMemory::default();
    match &block.content {
        super::Content::Recorded { index, held } => {
            out.recorded = true;
            out.index_ptr = Some(Arc::as_ptr(index).cast::<u8>() as usize);
            out.index_inline = size_of::<Index>();
            out.index_header = arc_header(index);
            out.hashes = index.hashes.len() * size_of::<u64>();
            out.arrival = match &index.arrival {
                Arrival::Ones => 0,
                Arrival::Small(bytes) => bytes.len(),
                Arrival::Words(words) => words.len() * size_of::<u32>(),
            };
            out.held_lines = match &held.lines {
                HeldLines::Lines(lines) => std::mem::size_of_val(&**lines),
                HeldLines::Compact(compact) => std::mem::size_of_val(&*compact.cells),
                HeldLines::Simple { .. } => 0,
            };
            if let Some(packed) = held.packed() {
                out.packed_ptr = Some(Arc::as_ptr(packed).cast::<u8>() as usize);
                out.packed_inline = size_of::<PackedBody>();
                out.packed_header = arc_header(packed);
                out.packed_bytes = packed.bytes.len();
            }
        }
        super::Content::Plain { headers, body } => {
            let line_header = size_of::<LineHeader>();
            out.plain_headers = headers.capacity() * line_header;
            out.plain_headers_spare = (headers.capacity() - headers.len()) * line_header;
            match body {
                Body::Open(builder) => {
                    let memory = super::body::memory::builder_memory(builder);
                    out.builder_box = memory.boxed;
                    out.builder_buffers = memory.buffers;
                    out.builder_spare = memory.spare;
                }
                Body::Closed(bytes) => {
                    out.plain_body = arc_header(bytes) + bytes.len();
                }
                Body::Packed(packed) => {
                    out.plain_packed_ptr = Some(Arc::as_ptr(packed).cast::<u8>() as usize);
                    out.plain_packed_inline = size_of::<PackedBody>();
                    out.plain_packed_header = arc_header(packed);
                    out.plain_packed_bytes = packed.bytes.len();
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::lines) enum Corruption {
    ShortenHashes,
    ShortenArrivals,
    ShortenHeldLines,
    ShiftHeldStart,
    OverflowHeldStart,
    EnlargeDescriptorLines,
    ExtendEnd,
    MarkRefused,
}

fn shorten<T>(items: &mut Box<[T]>, what: &str) {
    let mut shortened = std::mem::take(items).into_vec();
    assert!(shortened.len() > 1, "{what}");
    shortened.pop();
    *items = shortened.into_boxed_slice();
}

pub(in crate::lines) fn corrupt(block: &mut Block, corruption: Corruption) {
    match corruption {
        Corruption::ShortenHashes => {
            let super::Content::Recorded { index, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let index = Arc::get_mut(index).expect("the block holds its index alone");
            shorten(&mut index.hashes, "the hashes stay non-empty");
        }
        Corruption::ShortenArrivals => {
            let super::Content::Recorded { index, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let index = Arc::get_mut(index).expect("the block holds its index alone");
            match &mut index.arrival {
                super::recorded::Arrival::Ones => {
                    panic!("the block stores an arrival array");
                }
                super::recorded::Arrival::Small(arrivals) => {
                    shorten(arrivals, "the arrivals stay non-empty");
                }
                super::recorded::Arrival::Words(arrivals) => {
                    shorten(arrivals, "the arrivals stay non-empty");
                }
            }
        }
        Corruption::ShortenHeldLines => {
            let super::Content::Recorded { held, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let what = "the held lines stay non-empty";
            match &mut held.lines {
                HeldLines::Lines(lines) => shorten(lines, what),
                HeldLines::Compact(compact) => shorten(&mut compact.cells, what),
                HeldLines::Simple { .. } => panic!("the block holds recorded line geometry"),
            }
        }
        Corruption::ShiftHeldStart => {
            let front = block.front;
            let super::Content::Recorded { held, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            held.start = front + 1;
        }
        Corruption::OverflowHeldStart => {
            let super::Content::Recorded { held, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            held.start = usize::MAX;
        }
        Corruption::EnlargeDescriptorLines => {
            let super::Content::Recorded { index, .. } = &mut block.content else {
                panic!("the block has a record");
            };
            let index = Arc::get_mut(index).expect("the block holds its index alone");
            let lines = usize::from(index.recorded.descriptor.lines);
            assert_eq!(lines, index.hashes.len(), "the fixture starts valid");
            assert!(lines > 0, "the hashes are non-empty");
            index.recorded.descriptor.lines =
                u16::try_from(lines + 1).expect("the enlarged line count fits");
        }
        Corruption::ExtendEnd => {
            assert_eq!(block.end, block.len(), "the fixture starts valid");
            block.end = block.len() + 1;
        }
        Corruption::MarkRefused => {
            block.refused = true;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArrivalForm {
    Ones,
    Small,
    Words,
}

fn assert_arrival(values: &[u32], form: ArrivalForm, bytes: usize) {
    let arrival = super::recorded::Arrival::of(values);
    let actual_form = match &arrival {
        super::recorded::Arrival::Ones => ArrivalForm::Ones,
        super::recorded::Arrival::Small(_) => ArrivalForm::Small,
        super::recorded::Arrival::Words(_) => ArrivalForm::Words,
    };
    assert_eq!(actual_form, form, "arrival form");
    let actual_bytes = match &arrival {
        super::recorded::Arrival::Ones => 0,
        super::recorded::Arrival::Small(stored) => {
            assert_eq!(stored.len(), values.len(), "small length");
            for (index, (&byte, &value)) in stored.iter().zip(values).enumerate() {
                let expected = value
                    .checked_sub(1)
                    .and_then(|decremented| u8::try_from(decremented).ok());
                assert_eq!(Some(byte), expected, "small byte at index {index}");
            }
            std::mem::size_of_val(&**stored)
        }
        super::recorded::Arrival::Words(stored) => {
            assert_eq!(stored.as_ref(), values, "words preserve values");
            std::mem::size_of_val(&**stored)
        }
    };
    assert_eq!(actual_bytes, bytes, "arrival payload bytes");
    let mut sum = 0u64;
    for (index, &expected) in values.iter().enumerate() {
        let actual = arrival.get(index);
        assert_eq!(actual, expected, "get({index})");
        sum += u64::from(actual);
    }
    let expected_sum: u64 = values.iter().map(|&value| u64::from(value)).sum();
    assert_eq!(sum, expected_sum, "arrival sum in u64");
}

fn mixed_background() -> Vec<u32> {
    (0..256).map(|index| [1, 2, 3][index % 3]).collect()
}

#[test]
fn arrival_selection_keeps_ones_and_small_values_through_256() {
    let ones = vec![1; 256];
    assert_arrival(&ones, ArrivalForm::Ones, 0);

    let mut last_two = ones.clone();
    last_two[255] = 2;
    assert_arrival(&last_two, ArrivalForm::Small, 256);

    for value in [255, 256] {
        for at in [0, 255] {
            let mut values = mixed_background();
            values[at] = value;
            assert_arrival(&values, ArrivalForm::Small, 256);
        }
    }

    assert_arrival(&[1], ArrivalForm::Ones, 0);
    assert_arrival(&[256], ArrivalForm::Small, 1);
}

#[test]
fn arrival_selection_keeps_words_beyond_small_and_for_zero() {
    for value in [257, u32::MAX] {
        for at in [0, 255] {
            let mut values = mixed_background();
            values[at] = value;
            assert_arrival(&values, ArrivalForm::Words, 1024);
        }
    }

    assert_arrival(&[257], ArrivalForm::Words, 4);

    for at in [0, 255] {
        let mut values = vec![1; 256];
        values[at] = 0;
        assert_arrival(&values, ArrivalForm::Words, 1024);
    }
}

/// `block`, closed, packed and its record accepted: that record's reserve.
fn accepted(block: &mut Block) -> Reserve {
    let job = block
        .pack_job(|_| false)
        .expect("the closed block is packable");
    let packed = pack(&job);
    block.install(packed, false);
    let id = 37;
    let descriptor = {
        let geometry: Vec<GeometryLine> = plain_headers(block)
            .expect("plain headers")
            .iter()
            .map(GeometryLine::from)
            .collect();
        let bytes = packed_bytes(block).expect("packed bytes");
        *record_parts(id, 0, &geometry, bytes)
            .expect("record parts")
            .descriptor()
    };
    let reserve = Reserve {
        session: 1,
        generation: 2,
        id,
    };
    assert!(block.record(Recorded {
        reserve,
        descriptor,
    }));
    reserve
}

/// What a line is read by: its shape, its rows and whether it holds a unit.
fn reading(block: &Block, index: usize) -> (Shape, u32, bool) {
    (block.shape(index), block.rows(index), block.unit_at(index))
}

/// The bytes a compact line takes.
const COMPACT: usize = size_of::<u16>();

/// A fragment reads and lays its lines by their numbers in the whole record,
/// wherever in it the fragment starts and however it keeps them, and takes no
/// memory for them once its geometry is released.
#[test]
fn a_fragment_keeps_the_geometry_of_its_lines_by_their_numbers_in_the_record() {
    // The oldest line alone tells how all of them are kept: at the width of
    // the others, or at another.
    for (oldest, kept) in [(4, COMPACT), (5, size_of::<HeldLine>())] {
        let mut block = Block::new(0, 0, 4);
        for number in 0..12 {
            // One row to three, every third line with a wide sign.
            let wide = if number % 3 == 0 { "界" } else { "" };
            let text = format!("{}{wide}", "x".repeat(number % 7 + 1));
            let width = if number == 0 { oldest } else { 4 };
            block.push_line(Input::Rows(&printed(text.as_bytes(), width, 20), None));
        }
        block.close();
        let plain: Vec<_> = (0..12).map(|index| reading(&block, index)).collect();
        let units = |lines: Range<usize>| plain[lines].iter().filter(|line| line.2).count();
        assert_eq!((units(2..5), units(7..12)), (1, 1), "3 and 9");

        let reserve = accepted(&mut block);
        let whole: Vec<_> = (0..12).map(|index| reading(&block, index)).collect();
        assert_eq!(whole, plain);

        for mut fragment in block.fragment(&[2..5, 7..12]) {
            let lines = fragment.front..fragment.end;
            let bytes = |block: &Block| block_memory(block).held_lines;
            assert_eq!(held_start(&fragment), Some(lines.start));
            assert_eq!(bytes(&fragment), lines.len() * kept, "{lines:?}");
            for index in lines.clone() {
                assert_eq!(reading(&fragment, index), plain[index], "line {index}");
            }
            assert_eq!(fragment.unit_lines, units(lines.clone()), "{lines:?}");
            // Its oldest lines gone, it still starts where it did.
            for front in lines.clone() {
                fragment.front = front;
                fragment.refresh_units();
                let held = front..lines.end;
                assert_eq!(fragment.unit_lines, units(held), "from {front}");
            }
            fragment.front = lines.start;

            // Rows that no line's cells tell.
            let laid: Vec<u32> = lines.clone().map(|index| 100 + index as u32).collect();
            fragment.lay_lines(9, &laid);
            assert_eq!(bytes(&fragment), lines.len() * size_of::<HeldLine>());
            for (index, &rows) in lines.clone().zip(&laid) {
                let (shape, _, unit) = plain[index];
                let expected = (shape, rows, unit);
                assert_eq!(reading(&fragment, index), expected, "line {index}");
            }

            assert!(fragment.release_body(reserve));
            assert!(fragment.release_geometry(reserve, 9));
            assert_eq!(bytes(&fragment), 0, "{lines:?}");
            for index in lines {
                let line = (fragment.rows(index), fragment.unit_at(index));
                assert_eq!(line, (1, false), "line {index}");
            }
        }
    }
}

/// All lines of a record are kept whole when two bytes would lose something
/// of any one of them. Either way each reads as it did before the record.
#[test]
fn a_record_is_compact_only_when_that_loses_nothing_of_any_line() {
    const WIDE: usize = 1 << 14;
    let row = |cells: usize, width: usize, continues: bool| {
        let cell = |at| {
            let text = (at < cells).then_some('x');
            Cell::default().holding(text.into_iter())
        };
        vec![Row::of((0..width).map(cell).collect(), continues)]
    };
    // The most cells, a unit the last of them: every bit has its say.
    let full_with_unit = || {
        let mut cells = row(WIDE - 1, WIDE - 1, false)[0].cells().to_vec();
        let unit = printed("界".as_bytes(), 2, 20);
        cells[WIDE - 3..].clone_from_slice(unit[0].cells());
        vec![Row::of(cells, false)]
    };
    let whole = size_of::<HeldLine>();
    let cases = [
        (
            "a unit with room",
            4,
            printed("x界".as_bytes(), 4, 20),
            false,
            COMPACT,
        ),
        (
            "units whose gaps add a row",
            3,
            printed("界界界界".as_bytes(), 3, 20),
            false,
            whole,
        ),
        ("a continued line", 4, row(2, 4, true), false, whole),
        ("a full row", 4, row(4, 4, false), true, COMPACT),
        (
            "the most cells",
            WIDE,
            row(WIDE - 1, WIDE, false),
            false,
            COMPACT,
        ),
        (
            "the most cells, a unit and a full row",
            WIDE - 1,
            full_with_unit(),
            true,
            COMPACT,
        ),
        (
            "a cell too many",
            WIDE + 1,
            row(WIDE, WIDE + 1, false),
            false,
            whole,
        ),
        (
            "a cell too many in a full row",
            WIDE,
            row(WIDE, WIDE, false),
            true,
            whole,
        ),
    ];
    for (what, width, rows, filled, kept) in cases {
        let mut block = Block::new(0, 0, width);
        block.push_line(Input::Rows(&row(1, width, false), None));
        block.push_line(Input::Rows(&rows, None));
        block.close();
        let plain = [reading(&block, 0), reading(&block, 1)];
        assert_eq!(plain[1].0.filled(), filled, "{what}");
        accepted(&mut block);
        assert_eq!(block_memory(&block).held_lines, 2 * kept, "{what}");
        assert_eq!([reading(&block, 0), reading(&block, 1)], plain, "{what}");
    }
}

#[test]
fn words_arrival_shortening_reports_the_previous_length_error() {
    let mut arrivals = vec![1; 256];
    arrivals[0] = 256;
    arrivals[254] = 3;
    arrivals[255] = 200;
    let expected = arrivals.clone();
    let rows = printed(b"x", 4, 20);
    let mut block = Block::new(0, 0, 4);
    for &arrival in &arrivals {
        block.push_line(Input::Rows(&rows, Some(arrival)));
    }
    assert_eq!(block.len(), 256);
    accepted(&mut block);
    let super::Content::Recorded { index, .. } = &mut block.content else {
        panic!("the block has a record");
    };
    Arc::get_mut(index)
        .expect("the block holds its index alone")
        .arrival = super::recorded::Arrival::Words(arrivals.into_boxed_slice());
    let super::Content::Recorded { index, .. } = &block.content else {
        panic!("the block has a record");
    };
    let super::recorded::Arrival::Words(words) = &index.arrival else {
        panic!("the test builds Words arrivals");
    };
    assert_eq!(words.as_ref(), expected.as_slice());
    block.check(0, true).expect("the Words record is valid");
    for (index, &value) in expected.iter().enumerate() {
        assert_eq!(block.arrival(index), value, "arrival at index {index}");
    }

    corrupt(&mut block, Corruption::ShortenArrivals);
    let error = block
        .check(0, true)
        .expect_err("the shortened Words record is rejected");
    assert_eq!(error, "block 0 has 255 arrivals of 256 lines");
}
