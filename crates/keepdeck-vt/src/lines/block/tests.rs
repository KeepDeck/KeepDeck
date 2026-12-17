use std::sync::Arc;

use super::super::line::{GeometryLine, LineHeader};
use super::super::pack::{Packed, Source};
use super::{Block, Body, Input, Recorded};
use crate::lines::tests::printed;
use crate::lines::{pack, Reserve};
use crate::record::record_parts;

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
        Source::Packed(bytes) => Some(bytes),
        _ => None,
    }
}

pub(in crate::lines) fn closed_bytes(block: &Block) -> Option<&[u8]> {
    match block.source() {
        Source::Closed(bytes) => Some(bytes),
        _ => None,
    }
}

pub(in crate::lines) fn packed_owner(block: &Block) -> Option<&Arc<Packed>> {
    match &block.content {
        super::Content::Plain { body, .. } => match body {
            Body::Packed(packed) => Some(packed),
            _ => None,
        },
        super::Content::Recorded { held, .. } => Some(&held.packed),
    }
}

pub(in crate::lines) fn held_lines_ptr(block: &Block) -> Option<*const u8> {
    match &block.content {
        super::Content::Recorded { held, .. } => Some(held.lines.as_ptr().cast::<u8>()),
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
        super::Content::Recorded { held, .. } => Some(held.lines.len()),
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
    assert_eq!(held.lines.len(), expected.len());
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
            shorten(&mut held.lines, "the held lines stay non-empty");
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

#[test]
fn words_arrival_shortening_reports_the_previous_length_error() {
    let mut arrivals = vec![1; 256];
    arrivals[0] = 256;
    arrivals[254] = 3;
    arrivals[255] = 200;
    let expected = arrivals.clone();
    let rows = printed(b"x", 4, 20);
    let mut block = Block::new(0, 0);
    for &arrival in &arrivals {
        block.push_line(Input::Rows(&rows, Some(arrival)), 4);
    }
    assert_eq!(block.len(), 256);
    let job = block
        .pack_job(|_| false)
        .expect("the closed block is packable");
    let packed = pack(&job);
    block.install(packed, false);
    let id = 37;
    let descriptor = {
        let geometry: Vec<GeometryLine> = plain_headers(&block)
            .expect("plain headers")
            .iter()
            .map(GeometryLine::from)
            .collect();
        let bytes = packed_bytes(&block).expect("packed bytes");
        *record_parts(id, 0, &geometry, bytes)
            .expect("record parts")
            .descriptor()
    };
    assert!(block.record(Recorded {
        reserve: Reserve {
            session: 1,
            generation: 2,
            id,
        },
        descriptor,
    }));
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
